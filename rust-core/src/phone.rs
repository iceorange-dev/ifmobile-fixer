//! The phone's own device services, and the carrier package they bind to a SIM.
//!
//! An Apple-signed carrier bundle is sent unchanged inside a folder named after
//! the SIM; iOS then uses it for this SIM only. The restore package is the SIM's
//! own bundle without its SupportedSIMs: iOS removes what is bound to the SIM
//! and rejects the rest. The app keeps no record, the phone knows its state.

use crate::{tunnel, within, App, Event};
use anyhow::{ensure, Context, Result};
use idevice::afc::{opcode::AfcFopenMode, AfcClient};
use idevice::diagnostics_relay::DiagnosticsRelayClient;
use idevice::installation_proxy::InstallationProxyClient;
use idevice::lockdown::LockdownClient;
use idevice::remote_pairing::{
    connect_tls_psk_tunnel_native, RemotePairingClient, RpPairingFile, RpPairingSocket,
};
use idevice::rsd::RsdHandshake;
use idevice::tcp::{adapter::Adapter, handle::AdapterHandle};
use idevice::RsdService;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::sleep;

const REPAIR: &str = "com.apple.KDDI_BIGLOBE_LTE_only_jp";
const STAGING: &str = "PublicStaging/ifmobile.ipcc";

type Files = BTreeMap<String, plist::Data>;

/// Made by scripts/fetch_packages.py.
#[derive(Deserialize)]
struct Packages {
    /// By model and iOS release, such as "iPhone19,4 27.3".
    repair: BTreeMap<String, Package>,
    restore: Files,
}

#[derive(Deserialize)]
struct Package {
    version: String,
    files: Files,
}

impl Packages {
    fn load() -> Result<Self> {
        Ok(plist::from_bytes(include_bytes!("../carrier-packages.plist"))?)
    }
    /// The package with the bundle version built into this iOS.
    fn repair(&self, phone: &Values) -> Option<&Package> {
        let release: Vec<_> = phone.ios.split('.').take(2).collect();
        let key = format!("{} {}", phone.model, release.join("."));
        self.repair.get(&key)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) enum Slot {
    #[serde(rename = "kOne")]
    One,
    #[serde(rename = "kTwo")]
    Two,
}

/// What lockdownd says about the phone.
#[derive(Deserialize)]
struct Values {
    #[serde(rename = "ProductType")]
    model: String,
    #[serde(rename = "ProductVersion")]
    ios: String,
    #[serde(rename = "CarrierBundleInfoArray", default)]
    sims: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    #[serde(rename = "Slot")]
    slot: Slot,
    #[serde(rename = "MCC", default)]
    mcc: String,
    #[serde(rename = "MNC", default)]
    mnc: String,
    #[serde(rename = "InternationalMobileSubscriberIdentity", default)]
    imsi: String,
    #[serde(rename = "IntegratedCircuitCardIdentity", default)]
    iccid: String,
    #[serde(rename = "CFBundleIdentifier", default)]
    bundle: String,
    #[serde(rename = "CFBundleVersion", default)]
    version: String,
}

/// What the app shows of a SIM.
#[derive(Serialize)]
pub(crate) struct Sim {
    slot: Slot,
    condition: Condition,
    bundle: String,
    version: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Condition {
    /// Not on the Docomo network, which ifmobile uses.
    Other,
    Broken,
    /// Broken, and the app has no repair for this phone.
    Unsupported,
    /// Repaired for another iOS version.
    Outdated,
    Repaired,
}

impl Row {
    fn condition(&self, repair: Option<&str>) -> Condition {
        match (self.mcc.as_str(), self.mnc.as_str(), self.bundle.as_str()) {
            ("440", "10", REPAIR) if repair == Some(&self.version) => Condition::Repaired,
            ("440", "10", REPAIR) => Condition::Outdated,
            ("440", "10", _) if repair.is_none() => Condition::Unsupported,
            ("440", "10", _) => Condition::Broken,
            _ => Condition::Other,
        }
    }
    /// The folder name that binds a package to exactly this SIM. Only a SIM on
    /// the Docomo network gets one.
    fn selector(&self) -> Result<String> {
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        let docomo = self.imsi.starts_with("44010") && self.imsi.len() == 15;
        ensure!(
            docomo
                && (18..=22).contains(&self.iccid.len())
                && digits(&self.imsi)
                && digits(&self.iccid),
            "這張 SIM 不是可以修復的日本卡，或線路沒有開啟"
        );
        Ok(format!("{}_ID-{}_ID-.bundle", self.imsi, self.iccid))
    }
}

pub(crate) async fn read(pairing: &Path, app: &App) -> Result<()> {
    let sims = Phone::connect(pairing).await?.sims().await?;
    app.send(&Event::Phone { sims });
    Ok(())
}

pub(crate) async fn repair(slot: Slot, pairing: &Path, app: &App) -> Result<()> {
    let sims = Phone::connect(pairing).await?.repair(slot).await?;
    app.send(&Event::Phone { sims });
    Ok(())
}

/// iOS goes on using the removed repair until it restarts.
pub(crate) async fn restore(slot: Slot, pairing: &Path, app: &App) -> Result<()> {
    let mut phone = Phone::connect(pairing).await?;
    phone.install(slot, &Packages::load()?.restore).await?;
    app.send(&Event::Restarting {});
    phone.restart().await
}

struct Phone {
    tunnel: AdapterHandle,
    services: RsdHandshake,
}

impl Phone {
    /// Connects by Remote Pairing, through the tunnel this opens, to the list of
    /// services inside.
    async fn connect(pairing: &Path) -> Result<Self> {
        let pairing = RpPairingFile::read_from_file(pairing).await;
        let mut pairing = pairing.context("讀不到配對；請重新配對")?;
        // WireGuard may take 5 seconds to notice that the app is back.
        let silent = "手機沒有回應；請連上 Wi-Fi，並重新開關 WireGuard 的 ifmobile 通道";
        let stream = within(10, silent, TcpStream::connect((tunnel::PHONE, 49152))).await?;
        let mut client = RemotePairingClient::new(RpPairingSocket::new(stream), "ifmobile");
        // Only a phone that does not know the pairing asks for the code.
        let verify = client.connect(&mut pairing, async || "000000".to_string());
        within(10, "手機不接受這個配對；請重新配對", verify).await?;
        within(30, "無法建立與手機的加密連線；請再試一次", Self::open(client)).await
    }

    async fn open(mut client: RemotePairingClient<RpPairingSocket<TcpStream>>) -> Result<Self> {
        let tunnel = loop {
            // The phone may need a moment before it answers on the new port.
            let port = client.create_tcp_listener().await?;
            let dial = async {
                let stream = TcpStream::connect((tunnel::PHONE, port)).await?;
                connect_tls_psk_tunnel_native(stream, client.encryption_key()).await
            };
            match dial.await {
                Ok(tunnel) => break tunnel,
                Err(_) => sleep(Duration::from_millis(500)).await,
            }
        };
        let (own, phone) =
            (tunnel.info.client_address.parse()?, tunnel.info.server_address.parse()?);
        let (mtu, port) = (usize::from(tunnel.info.mtu), tunnel.info.server_rsd_port);
        let mut adapter = Adapter::new(Box::new(tunnel.into_inner()), own, phone);
        adapter.set_mss(mtu.saturating_sub(60));
        let mut tunnel = adapter.to_async_handle();
        let services = RsdHandshake::new(tunnel.connect(port).await?).await?;
        Ok(Self { tunnel, services })
    }

    async fn service<S: RsdService>(&mut self) -> Result<S> {
        within(10, "與手機的連線中斷了；請再試一次", self.services.connect(&mut self.tunnel)).await
    }

    async fn values(&mut self) -> Result<Values> {
        let mut lockdown: LockdownClient = self.service().await?;
        let answer = lockdown.get_value(None, None);
        let values = within(5, "讀不到 SIM 狀態；請再試一次", answer).await?;
        plist::from_value(&values).context("看不懂手機回報的 SIM 資料")
    }

    async fn sims(&mut self) -> Result<Vec<Sim>> {
        let values = self.values().await?;
        let packages = Packages::load()?;
        let repair = packages.repair(&values).map(|package| package.version.as_str());
        let sim = |row: Row| Sim {
            condition: row.condition(repair),
            slot: row.slot,
            bundle: row.bundle,
            version: row.version,
        };
        Ok(values.sims.into_iter().map(sim).collect())
    }

    /// Sends the repair and waits until the SIM uses it, which took two seconds
    /// on iOS 27.3.1.
    async fn repair(&mut self, slot: Slot) -> Result<Vec<Sim>> {
        let packages = Packages::load()?;
        let package = packages.repair(&self.values().await?);
        let package = package.context("App 還不支援這個機型或 iOS 版本")?;
        self.install(slot, &package.files).await?;
        let repaired = |sim: &Sim| sim.slot == slot && sim.condition == Condition::Repaired;
        let switched = async {
            loop {
                sleep(Duration::from_secs(1)).await;
                // The phone may not answer while it switches.
                match self.sims().await {
                    Ok(sims) if sims.iter().any(repaired) => return anyhow::Ok(sims),
                    Ok(_) | Err(_) => {}
                }
            }
        };
        within(20, "修復已送出但還沒生效；請重新開機後再看一次", switched).await
    }

    async fn restart(&mut self) -> Result<()> {
        let mut diagnostics: DiagnosticsRelayClient = self.service().await?;
        let restart = async {
            diagnostics.restart().await?;
            // The phone does not go down before this.
            diagnostics.goodbye().await
        };
        within(15, "已還原；請自己重新開機，之後才會生效", restart).await
    }

    async fn install(&mut self, slot: Slot, files: &Files) -> Result<()> {
        let values = self.values().await?;
        let sim = values.sims.iter().find(|sim| sim.slot == slot);
        let selector = sim.context("找不到這張 SIM")?.selector()?;
        let mut afc: AfcClient = self.service().await?;
        within(60, "無法把電信設定傳到手機；請再試一次", upload(&mut afc, &selector, files))
            .await?;
        let options = plist::Dictionary::from_iter([("PackageType", "CarrierBundle")]);
        let mut installer: InstallationProxyClient = self.service().await?;
        let answer = installer.install(STAGING, Some(options.into()));
        let answer = within(90, "手機沒有完成安裝；請再試一次", answer).await;
        drop(afc.remove_all(STAGING).await);
        answer
    }
}

async fn upload(afc: &mut AfcClient, selector: &str, files: &Files) -> Result<()> {
    // Left behind by an attempt that was cut off, if any.
    drop(afc.remove_all(STAGING).await);
    for (name, data) in files {
        let path = format!("{STAGING}/Payload/{selector}/{name}");
        let (folder, _) = path.rsplit_once('/').unwrap_or_default();
        afc.mk_dir(folder).await?;
        let mut file = afc.open(path, AfcFopenMode::WrOnly).await?;
        file.write_entire(data.as_ref()).await?;
        file.close().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(ios: &str, network: (&str, &str), bundle: (&str, &str)) -> Values {
        let sim = Row {
            slot: Slot::One,
            mcc: network.0.into(),
            mnc: network.1.into(),
            imsi: "440100000000001".into(),
            iccid: "8981100000000000001".into(),
            bundle: bundle.0.into(),
            version: bundle.1.into(),
        };
        Values { model: "iPhone19,4".into(), ios: ios.into(), sims: vec![sim] }
    }

    #[test]
    fn the_repair_matches_the_ios_release() {
        let packages = Packages::load().unwrap();
        let version =
            |ios| Some(packages.repair(&phone(ios, ("", ""), ("", "")))?.version.as_str());
        assert_eq!(version("27.1"), Some("72.0"));
        assert_eq!(version("27.2.1"), Some("73.0"));
        assert_eq!(version("27.3.1"), Some("74.0"));
        assert_eq!(version("27.4"), None);
        let sims = |files: &Files| {
            let carrier: plist::Dictionary =
                plist::from_bytes(files["carrier.plist"].as_ref()).unwrap();
            carrier["SupportedSIMs"].as_array().unwrap().len()
        };
        assert_eq!(sims(&packages.restore), 0);
        assert!(packages.repair.values().all(|package| sims(&package.files) > 0));
    }

    #[test]
    fn the_phone_alone_decides_the_condition() {
        let condition =
            |network, bundle, repair| phone("27.3.1", network, bundle).sims[0].condition(repair);
        let docomo = ("440", "10");
        assert_eq!(
            condition(docomo, ("com.apple.Docomo_jp", "74.0"), Some("74.0")),
            Condition::Broken
        );
        assert_eq!(condition(docomo, (REPAIR, "74.0"), Some("74.0")), Condition::Repaired);
        assert_eq!(condition(docomo, (REPAIR, "73.0"), Some("74.0")), Condition::Outdated);
        assert_eq!(condition(docomo, (REPAIR, "74.0"), None), Condition::Outdated);
        assert_eq!(condition(docomo, ("com.apple.Docomo_jp", ""), None), Condition::Unsupported);
        assert_eq!(condition(("440", "51"), (REPAIR, "74.0"), Some("74.0")), Condition::Other);
    }

    #[test]
    fn a_package_is_bound_to_one_complete_sim() {
        let mut sim = phone("", ("", ""), ("", "")).sims.remove(0);
        let expected = "440100000000001_ID-8981100000000000001_ID-.bundle";
        assert_eq!(sim.selector().unwrap(), expected);
        sim.imsi = "466970000000001".into();
        assert!(sim.selector().is_err());
        (sim.imsi, sim.iccid) = ("440100000000001".into(), String::new());
        assert!(sim.selector().is_err());
    }
}
