//! SIM-scoped carrier packages, after CarrierSelector (MIT).
//!
//! An Apple-signed carrier bundle is sent unchanged inside a folder named after
//! the SIM's IMSI and ICCID; iOS then uses that package for this SIM only. To
//! remove it, the SIM's own carrier bundle is sent with an empty SupportedSIMs
//! list: iOS deletes the package bound to the SIM and rejects the new one.
use crate::ffi_util::{cstr, opt_str};
use crate::tunnel::{connect_tunnel, random_hex, ALLogCallback, AppDeviceTunnel, Logger};
use idevice::afc::{errors::AfcError, opcode::AfcFopenMode, AfcClient};
use idevice::services::installation_proxy::InstallationProxyError;
use idevice::IdeviceError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use sha2::{Digest, Sha256};
use std::ffi::{c_char, c_void};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The bundle that repairs voice for the ifmobile SIM, and the SIM's own one.
const DONOR: &str = "KDDI_BIGLOBE_LTE_only_jp";
const NATIVE: &str = "Docomo_jp";
const IMSI_KEY: &str = "InternationalMobileSubscriberIdentity";
const ICCID_KEY: &str = "IntegratedCircuitCardIdentity";

type Files = Vec<(String, Vec<u8>)>;

fn check(ok: bool, msg: &str) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(msg.into())
    }
}
fn hash(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}
fn id(bundle: &str) -> String {
    format!("com.apple.{bundle}")
}
fn safe(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with('/')
        && !n.contains('\\')
        && n.split('/').all(|x| !matches!(x, "" | "." | ".."))
}
fn save<T: Serialize>(p: &Path, v: &T) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let b = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    f.write_all(&b).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    std::fs::rename(tmp, p).map_err(|e| e.to_string())
}
fn load<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T, String> {
    serde_json::from_slice(&std::fs::read(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Packages

/// The folder name that binds a package to exactly one SIM.
fn selector(imsi: &str, iccid: &str) -> Result<String, String> {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    check(
        imsi.len() == 15 && imsi.starts_with("44010") && digits(imsi),
        "日本卡識別碼不合法",
    )?;
    check(
        (18..=22).contains(&iccid.len()) && digits(iccid),
        "無法取得日本卡的 ICCID",
    )?;
    Ok(format!("{imsi}_ID-{iccid}_ID-.bundle"))
}
/// The firmware set to send: the newest one that is not newer than the phone.
fn bundle_set(ios: &str) -> &'static str {
    let mut parts = ios.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    if (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (27, 2) {
        "27.2"
    } else {
        "27.0"
    }
}
/// One bundle's files from the archive made by scripts/fetch_bundles.py.
fn bundle(archive: &[u8], set: &str, name: &str) -> Result<Files, String> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(io::Cursor::new(archive)).map_err(|e| e.to_string())?;
    let prefix = format!("{set}/{name}.bundle/");
    let mut files = Files::new();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = e.name().strip_prefix(&prefix).map(str::to_string) else {
            continue;
        };
        check(safe(&rel), "電信包路徑不合法")?;
        let mut b = Vec::new();
        e.read_to_end(&mut b).map_err(|e| e.to_string())?;
        files.push((rel, b));
    }
    let info = files
        .iter()
        .find(|(n, _)| n == "Info.plist")
        .and_then(|(_, b)| plist::Value::from_reader(io::Cursor::new(b)).ok())
        .and_then(|v| v.into_dictionary());
    check(
        info.map(|d| string(&d, "CFBundleIdentifier")) == Some(id(name)),
        "電信包內容不符",
    )?;
    Ok(files)
}
/// The same files with only SupportedSIMs emptied. iOS answers such a package
/// by deleting the one bound to the SIM and rejecting this one.
fn without_sims(mut files: Files) -> Result<Files, String> {
    let (_, bytes) = files
        .iter_mut()
        .find(|(n, _)| n == "carrier.plist")
        .ok_or("電信包缺少 carrier.plist")?;
    let mut carrier =
        plist::Value::from_reader(io::Cursor::new(&bytes)).map_err(|e| e.to_string())?;
    carrier
        .as_dictionary_mut()
        .and_then(|d| d.get_mut("SupportedSIMs"))
        .and_then(|v| v.as_array_mut())
        .ok_or("電信包缺少 SupportedSIMs")?
        .clear();
    let mut out = Vec::new();
    if bytes.starts_with(b"bplist") {
        plist::to_writer_binary(&mut out, &carrier)
    } else {
        plist::to_writer_xml(&mut out, &carrier)
    }
    .map_err(|e| e.to_string())?;
    *bytes = out;
    Ok(files)
}

// ---------------------------------------------------------------------------
// Sending

async fn mkdir(a: &mut AfcClient, p: &str) -> Result<(), String> {
    let mut cursor = String::new();
    for n in p.split('/').filter(|x| !x.is_empty()) {
        if !cursor.is_empty() {
            cursor.push('/')
        }
        cursor.push_str(n);
        match a.get_file_info(cursor.as_str()).await {
            Ok(x) => check(x.st_ifmt == "S_IFDIR", "建立路徑遇到非資料夾")?,
            Err(IdeviceError::Afc(AfcError::ObjectNotFound)) => a
                .mk_dir(cursor.as_str())
                .await
                .map_err(|e| format!("AFC mkdir: {e:?}"))?,
            Err(e) => return Err(format!("AFC stat: {e:?}")),
        }
    }
    Ok(())
}
async fn put(a: &mut AfcClient, p: &str, b: &[u8]) -> Result<(), String> {
    let mut f = a
        .open(p, AfcFopenMode::WrOnly)
        .await
        .map_err(|e| format!("AFC create: {e:?}"))?;
    let r = f
        .write_entire(b)
        .await
        .map_err(|e| format!("AFC write: {e:?}"));
    let _ = f.close().await;
    r?;
    let mut f = a
        .open(p, AfcFopenMode::RdOnly)
        .await
        .map_err(|e| format!("AFC open: {e:?}"))?;
    let back = f
        .read_entire()
        .await
        .map_err(|e| format!("AFC read: {e:?}"));
    let _ = f.close().await;
    check(back? == b, "檔案寫入比對失敗")
}
enum Answer {
    Complete,
    Refused(String),
    /// The request went out but its answer did not arrive.
    Lost,
}
/// Upload one package and ask iOS to install it, exactly once. `dispatching`
/// runs right before the request leaves; an error before that point means
/// nothing was sent.
async fn send(
    t: &mut AppDeviceTunnel,
    files: &Files,
    selector: &str,
    log: &Logger,
    dispatching: impl FnOnce() -> Result<(), String>,
) -> Result<Answer, String> {
    let mut a = t.connect_afc(log).await?;
    let mut ip = t.connect_installation_proxy(log).await?;
    let dest = format!("PublicStaging/ifmobile-{}.ipcc", random_hex(8));
    let upload = async {
        for (name, bytes) in files {
            let path = format!("{dest}/Payload/{selector}/{name}");
            mkdir(&mut a, Path::new(&path).parent().unwrap().to_str().unwrap()).await?;
            put(&mut a, &path, bytes).await?;
        }
        dispatching()
    }
    .await;
    if let Err(e) = upload {
        let _ = a.remove_all(dest).await;
        return Err(e);
    }
    let options = plist::Value::Dictionary(plist::Dictionary::from_iter([(
        "PackageType".to_string(),
        plist::Value::String("CarrierBundle".into()),
    )]));
    let answer = tokio::time::timeout(
        Duration::from_secs(90),
        ip.install(dest.as_str(), Some(options)),
    )
    .await;
    let _ = a.remove_all(dest).await;
    Ok(match answer {
        Ok(Ok(())) => Answer::Complete,
        Ok(Err(IdeviceError::InstallationProxy(InstallationProxyError::OperationFailed(e)))) => {
            Answer::Refused(e)
        }
        Ok(Err(e)) => {
            log.log(format!("tunnel: install answer lost: {e:?}"));
            Answer::Lost
        }
        Err(_) => {
            log.log("tunnel: install answer timed out");
            Answer::Lost
        }
    })
}

// ---------------------------------------------------------------------------
// SIMs

fn string(d: &plist::Dictionary, k: &str) -> String {
    d.get(k).and_then(|v| v.as_string()).unwrap_or("").into()
}
fn rows(d: &plist::Dictionary) -> Vec<plist::Dictionary> {
    d.get("CarrierBundleInfoArray")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_dictionary().cloned())
                .collect()
        })
        .unwrap_or_default()
}
fn sim_id(r: &plist::Dictionary) -> String {
    hash(string(r, IMSI_KEY).as_bytes())
}
/// Written when a repair package is sent to a SIM. It tells the ifmobile SIM
/// apart from any other Docomo-network SIM, and remembers that a package may
/// be bound to it even while iOS does not use it yet.
#[derive(Serialize, Deserialize)]
struct Receipt {
    device: String,
    sim: String,
    #[serde(default)]
    bound: bool,
}
type Known = std::collections::BTreeSet<String>;
fn known_sims(root: &Path, device: &str) -> Known {
    let mut out = Known::new();
    if let Ok(dir) = std::fs::read_dir(root.join("bindings")) {
        for entry in dir.flatten() {
            if let Ok(r) = load::<Receipt>(&entry.path()) {
                if r.device == device {
                    out.insert(r.sim);
                }
            }
        }
    }
    out
}
fn report(d: &plist::Dictionary, known: &Known) -> J {
    let carriers: Vec<J> = rows(d)
        .iter()
        .map(|r| {
            json!({
                "slot": string(r, "Slot"),
                "mcc": string(r, "MCC"),
                "mnc": string(r, "MNC"),
                "bundle": string(r, "CFBundleIdentifier"),
                "version": string(r, "CFBundleVersion"),
                "ifmobile": !string(r, IMSI_KEY).is_empty() && known.contains(&sim_id(r)),
            })
        })
        .collect();
    json!({
        "model": string(d, "ProductType"),
        "ios": string(d, "ProductVersion"),
        "build": string(d, "BuildVersion"),
        "carriers": carriers,
        "ims": "需以日誌或實際通話確認；電信包載入不代表語音已註冊",
    })
}
// Choose the SIM to act on among the active Docomo 44010 SIMs. A travel eSIM
// on the Docomo network carries the same MCC/MNC as ifmobile, so the count
// alone is not enough.
fn pick(sims: &[String], known: &Known, apply: bool) -> Result<usize, String> {
    check(
        !sims.is_empty(),
        "找不到已啟用的 Docomo 44010 日本卡；請確認 ifmobile 線路已開啟",
    )?;
    let mine: Vec<usize> = (0..sims.len())
        .filter(|i| known.contains(&sims[*i]))
        .collect();
    if mine.len() == 1 {
        return Ok(mine[0]);
    }
    check(
        sims.len() == 1,
        "有多張 Docomo 44010 門號，無法判斷哪一張是 ifmobile；請先暫時關閉另一張",
    )?;
    // Restoring a SIM that was never repaired would report success while the
    // repaired ifmobile SIM, currently switched off, keeps its package.
    check(
        apply || known.is_empty(),
        "目前啟用的日本卡不是先前修復的 ifmobile；請開啟 ifmobile 線路後再還原",
    )?;
    Ok(0)
}
fn japanese(
    d: &plist::Dictionary,
    known: &Known,
    apply: bool,
) -> Result<plist::Dictionary, String> {
    let all: Vec<_> = rows(d)
        .into_iter()
        .filter(|r| string(r, "MCC") == "440" && string(r, "MNC") == "10")
        .collect();
    let sims: Vec<String> = all.iter().map(sim_id).collect();
    Ok(all[pick(&sims, known, apply)?].clone())
}
/// Whether a package has to be sent. `bound` means an earlier repair package
/// may still be attached to the SIM although iOS does not use it.
fn needs_send(apply: bool, current: &str, bound: bool) -> Result<bool, String> {
    let native = current == id(NATIVE);
    if !apply {
        return Ok(bound || !native);
    }
    if current == id(DONOR) {
        return Ok(false);
    }
    check(
        native,
        "日本卡目前不是 Docomo 原生設定；請先按「還原原生設定」",
    )?;
    // A second package on top of one whose outcome is unknown could undo it.
    check(
        !bound,
        "修復已送出但尚未生效；請重新開機後按「重新讀取」。若仍是原生設定，請先按「還原原生設定」再套用",
    )?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// Operations

async fn execute(
    pair: String,
    root: PathBuf,
    bundles: PathBuf,
    action: String,
    log: &Logger,
) -> Result<J, String> {
    let bindings = root.join("bindings");
    std::fs::create_dir_all(&bindings).map_err(|e| e.to_string())?;
    let mut t = connect_tunnel(&std::fs::read(pair).map_err(|e| e.to_string())?, log).await?;
    let before = t.values().await?;
    let device = hash(string(&before, "UniqueDeviceID").as_bytes());
    let known = known_sims(&root, &device);
    if action == "inspect" {
        return Ok(report(&before, &known));
    }
    if action == "restart" {
        log.log("要求手機重新開機…");
        let answer = tokio::time::timeout(Duration::from_secs(15), t.restart(log)).await;
        if let Ok(Err(e)) = &answer {
            log.log(format!("tunnel: {e}"));
        }
        check(
            matches!(answer, Ok(Ok(()))),
            "手機沒有確認重新開機；若沒有自動重開，請手動重新開機",
        )?;
        let mut out = report(&before, &known);
        out["operation"] = json!(action);
        return Ok(out);
    }
    check(matches!(action.as_str(), "apply" | "restore"), "未知操作")?;
    let apply = action == "apply";
    let ios = string(&before, "ProductVersion");
    // Only this model's bundles are shipped. Removing a package stays possible
    // on anything else, or a repair could never be undone.
    check(
        !apply || (string(&before, "ProductType") == "iPhone19,4" && ios.starts_with("27.")),
        "套用修復僅支援 iPhone19,4／iOS 27",
    )?;
    let jp = japanese(&before, &known, apply)?;
    let (imsi, iccid) = (string(&jp, IMSI_KEY), string(&jp, ICCID_KEY));
    let name = selector(&imsi, &iccid)?;
    let sim = hash(imsi.as_bytes());
    let path = bindings.join(format!("{sim}.json"));
    let mark = |bound: bool| {
        save(
            &path,
            &Receipt {
                device: device.clone(),
                sim: sim.clone(),
                bound,
            },
        )
    };
    let receipt = load::<Receipt>(&path).ok().filter(|r| r.device == device);
    let bound = receipt.as_ref().is_some_and(|r| r.bound);

    let sending = needs_send(apply, &string(&jp, "CFBundleIdentifier"), bound)?;
    if sending {
        let archive = std::fs::read(&bundles).map_err(|e| e.to_string())?;
        check(
            hash(&archive) == include_str!("../bundles.sha256").trim(),
            "電信包校驗失敗",
        )?;
        let files = bundle(
            &archive,
            bundle_set(&ios),
            if apply { DONOR } else { NATIVE },
        )?;
        let files = if apply { files } else { without_sims(files)? };
        log.log(if apply {
            "送出日本卡的修復電信包…"
        } else {
            "送出日本卡的還原要求…"
        });
        // The receipt is written before the request leaves, so an attempt that
        // is cut off afterwards is never repeated blindly.
        let answer = send(&mut t, &files, &name, log, || {
            if apply {
                mark(true)
            } else {
                Ok(())
            }
        })
        .await
        // The phone may quote the staging path, which carries both identifiers.
        .map_err(|e| e.replace(&imsi, "[IMSI]").replace(&iccid, "[ICCID]"))?;
        match answer {
            Answer::Refused(e) => {
                if apply {
                    mark(false)?;
                }
                let e = e.replace(&imsi, "[IMSI]").replace(&iccid, "[ICCID]");
                return Err(format!("手機拒絕了這個電信包：{e}"));
            }
            Answer::Complete if !apply && receipt.is_some() => mark(false)?,
            Answer::Complete => {}
            Answer::Lost => log.log("未收到安裝結果；不會自動重送"),
        }
    }
    let mut out = report(&before, &known_sims(&root, &device));
    out["operation"] = json!(action);
    // iOS only starts using a changed package after a restart, so the state
    // read back before one would prove nothing.
    out["pending"] = json!(sending);
    Ok(out)
}
// iOS GCD workers have a small stack. Remote-pairing async state plus JSON
// decoding can exhaust it. Construct and
// poll the future only on this explicitly sized worker, never on the FFI caller.
fn on_carrier_worker<F, T>(f: F) -> Result<T, String>
where
    F: FnOnce() -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new()
        .name("ifmobile-carrier".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(f)
        .map_err(|e| format!("無法建立連線執行緒：{e}"))?
        .join()
        .map_err(|_| "連線執行緒失敗；請按「重新讀取」確認狀態".to_string())?
}
/// Inspect, apply, restore or restart. `bundles` is the path of carrier-bundles.zip.
///
/// # Safety
/// All pointer args must be null or valid for their documented types.
#[no_mangle]
pub unsafe extern "C" fn im_carrier_run(
    pair: *const c_char,
    root: *const c_char,
    bundles: *const c_char,
    action: *const c_char,
    cb: ALLogCallback,
    ctx: *mut c_void,
    out: *mut *mut c_char,
    err: *mut *mut c_char,
) -> i32 {
    if !out.is_null() {
        *out = std::ptr::null_mut()
    }
    if !err.is_null() {
        *err = std::ptr::null_mut()
    }
    let pair = opt_str(pair, "");
    let root = PathBuf::from(opt_str(root, ""));
    let bundles = PathBuf::from(opt_str(bundles, ""));
    let action = opt_str(action, "inspect");
    let log = Logger { cb, ctx };
    let result = on_carrier_worker(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .thread_stack_size(4 * 1024 * 1024)
            .max_blocking_threads(4)
            .build()
            .map_err(|e| e.to_string())?;
        rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(300),
                execute(pair, root, bundles, action, &log),
            )
            .await
            .map_err(|_| "操作逾時；請按「重新讀取」確認狀態".to_string())?
        })
    });
    match result {
        Ok(v) => {
            if !out.is_null() {
                *out = cstr(v.to_string())
            }
            0
        }
        Err(e) => {
            if !err.is_null() {
                *err = cstr(e)
            }
            1
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const IMSI: &str = "440100000000001";
    const ICCID: &str = "8981100000000000001";
    fn shipped() -> Vec<u8> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Resources/carrier-bundles.zip"
        );
        std::fs::read(path).expect("run scripts/fetch_bundles.py first")
    }
    fn carrier(files: &Files) -> plist::Dictionary {
        let bytes = &files.iter().find(|(n, _)| n == "carrier.plist").unwrap().1;
        plist::Value::from_reader(io::Cursor::new(bytes))
            .unwrap()
            .into_dictionary()
            .unwrap()
    }
    #[test]
    fn selector_needs_both_full_identifiers() {
        assert_eq!(
            selector(IMSI, ICCID).unwrap(),
            "440100000000001_ID-8981100000000000001_ID-.bundle"
        );
        assert!(selector("466970000000001", ICCID).is_err());
        assert!(selector("44010000000000", ICCID).is_err());
        assert!(selector(IMSI, "").is_err());
        assert!(selector(IMSI, "89811000000000000").is_err());
        assert!(selector(IMSI, "898110000000000000F").is_err());
    }
    #[test]
    fn firmware_set_follows_the_phone() {
        assert_eq!(bundle_set("27.0.1"), "27.0");
        assert_eq!(bundle_set("27.1"), "27.0");
        assert_eq!(bundle_set("27.2"), "27.2");
        assert_eq!(bundle_set("27.2.1"), "27.2");
        assert_eq!(bundle_set("28.0"), "27.2");
        assert_eq!(bundle_set("26.7"), "27.0");
    }
    #[test]
    fn shipped_bundles_are_the_pinned_apple_files() {
        let archive = shipped();
        assert_eq!(hash(&archive), include_str!("../bundles.sha256").trim());
        for (set, version) in [("27.0", "72.0"), ("27.2", "73.0")] {
            for name in [DONOR, NATIVE] {
                let files = bundle(&archive, set, name).unwrap();
                let info = &files.iter().find(|(n, _)| n == "Info.plist").unwrap().1;
                let info = plist::Value::from_reader(io::Cursor::new(info)).unwrap();
                let info = info.as_dictionary().unwrap();
                assert_eq!(string(info, "CFBundleVersion"), version);
                assert!(files.iter().any(|(n, _)| n == "signatures/common.plist"));
            }
            // A donor without SIMs would be answered like a removal request.
            let donor = carrier(&bundle(&archive, set, DONOR).unwrap());
            assert!(!donor["SupportedSIMs"].as_array().unwrap().is_empty());
        }
        assert!(bundle(&archive, "27.0", "Unknown_jp").is_err());
    }
    #[test]
    fn removal_request_only_empties_supported_sims() {
        let archive = shipped();
        for set in ["27.0", "27.2"] {
            let original = bundle(&archive, set, NATIVE).unwrap();
            let reset = without_sims(original.clone()).unwrap();
            assert_eq!(reset.len(), original.len());
            for (a, b) in original.iter().zip(&reset) {
                assert_eq!(a.0, b.0);
                assert_eq!(a.1 == b.1, a.0 != "carrier.plist");
            }
            assert!(reset
                .iter()
                .any(|(n, b)| n == "carrier.plist" && b.starts_with(b"bplist")));
            let (mut was, now) = (carrier(&original), carrier(&reset));
            assert!(was["SupportedSIMs"]
                .as_array()
                .unwrap()
                .contains(&plist::Value::String("44010".into())));
            assert!(now["SupportedSIMs"].as_array().unwrap().is_empty());
            was.insert("SupportedSIMs".into(), plist::Value::Array(vec![]));
            assert_eq!(was, now);
        }
    }
    #[test]
    fn sends_only_when_something_has_to_change() {
        let (donor, native) = (id(DONOR), id(NATIVE));
        // Apply: once, from the native bundle only.
        assert_eq!(needs_send(true, &native, false), Ok(true));
        assert_eq!(needs_send(true, &donor, false), Ok(false));
        assert_eq!(needs_send(true, &donor, true), Ok(false));
        assert!(needs_send(true, &native, true).is_err());
        assert!(needs_send(true, "com.apple.Unrelated", false).is_err());
        // Restore: whenever a package is or may be attached.
        assert_eq!(needs_send(false, &native, false), Ok(false));
        assert_eq!(needs_send(false, &native, true), Ok(true));
        assert_eq!(needs_send(false, &donor, false), Ok(true));
        assert_eq!(needs_send(false, "com.apple.Unrelated", false), Ok(true));
    }
    #[test]
    fn receipts_identify_the_sim_per_device() {
        let root = std::env::temp_dir().join(format!("ifmobile-test-{}", random_hex(12)));
        let dir = root.join("bindings");
        std::fs::create_dir_all(&dir).unwrap();
        // Written by 1.0.x, before `bound` existed.
        std::fs::write(
            dir.join("old.json"),
            r#"{"device":"device-a","sim":"sim-a","original":null}"#,
        )
        .unwrap();
        let old: Receipt = load(&dir.join("old.json")).unwrap();
        assert!(!old.bound);
        save(
            &dir.join("new.json"),
            &Receipt {
                device: "device-b".into(),
                sim: "sim-b".into(),
                bound: true,
            },
        )
        .unwrap();
        assert!(load::<Receipt>(&dir.join("new.json")).unwrap().bound);
        assert_eq!(known_sims(&root, "device-a"), ["sim-a".to_string()].into());
        assert_eq!(known_sims(&root, "device-b"), ["sim-b".to_string()].into());
        assert!(known_sims(&root, "device-c").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
    #[test]
    fn picks_the_repaired_sim_among_docomo_sims() {
        let (a, b) = ("sim-a".to_string(), "sim-b".to_string());
        let none = Known::new();
        let known: Known = [a.clone()].into_iter().collect();
        // No Docomo SIM at all.
        assert!(pick(&[], &none, true).is_err());
        // A single SIM and no history: the only candidate, for either action.
        assert_eq!(pick(&[a.clone()], &none, true), Ok(0));
        assert_eq!(pick(&[a.clone()], &none, false), Ok(0));
        // Two Docomo SIMs: the repaired one wins regardless of slot order.
        assert_eq!(pick(&[b.clone(), a.clone()], &known, false), Ok(1));
        assert_eq!(pick(&[a.clone(), b.clone()], &known, true), Ok(0));
        // Two Docomo SIMs and no way to tell them apart.
        assert!(pick(&[a.clone(), b.clone()], &none, true).is_err());
        // Only another Docomo SIM is active while ifmobile is switched off:
        // restore must not report success, a first apply to a new SIM may run.
        assert!(pick(&[b.clone()], &known, false).is_err());
        assert_eq!(pick(&[b.clone()], &known, true), Ok(0));
    }
    #[test]
    fn small_ffi_caller_uses_dedicated_stack() {
        // Exercise a 512 KiB caller, matching the failing iOS GCD worker.
        #[inline(never)]
        fn deep_work() -> Result<usize, String> {
            let mut buffer = [0u8; 1024 * 1024];
            for (i, b) in buffer.iter_mut().enumerate() {
                *b = (i % 251) as u8;
            }
            Ok(std::hint::black_box(&buffer)
                .iter()
                .map(|b| *b as usize)
                .sum())
        }
        let sum = std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(|| on_carrier_worker(deep_work))
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        assert!(sum > 0);
    }
}
