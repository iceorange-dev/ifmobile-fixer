//! Pairing on the phone itself: the app plays a Mac that offers to pair, and the
//! user picks it in Settings › Privacy & Security › Developer Mode.

use crate::{within, App, Event};
use anyhow::{Context, Result};
use idevice::remote_pairing::{PairableHost, PairableHostInfo, RpPairingFile, RpPairingSocket};
use std::net::Ipv4Addr;
use std::path::Path;
use tokio::net::TcpListener;

const NAME: &str = "ifmobile Helper";

pub(crate) async fn pair(path: &Path, app: &App) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    let mut pairing = RpPairingFile::generate(NAME);
    let host = PairableHostInfo::generate(NAME, "Mac17,7");
    let name = pairing.identifier.clone();
    app.send(&Event::Advertise {
        port: listener.local_addr()?.port(),
        txt: host.mdns_txt_records(&name).into_iter().collect(),
        name,
    });
    let accept = listener.accept();
    let (stream, _) = within(300, "手機沒有開始配對；請再試一次", accept).await?;
    let mut host = PairableHost::new(RpPairingSocket::new_device(stream), host);
    let handshake = host.accept(&mut pairing, async |code| app.send(&Event::Pin { code }));
    within(300, "配對沒有完成；請再試一次", handshake).await?;
    pairing.write_to_file(path).await.context("無法儲存配對")?;
    app.send(&Event::Paired {});
    Ok(())
}
