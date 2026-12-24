//! Hands the voice profile to Safari, which lets the user install it in Settings.

use crate::{App, Event};
use anyhow::Result;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const PROFILE: &[u8] = include_bytes!("../voice.mobileconfig");

async fn answer(mut safari: TcpStream) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/x-apple-aspen-config\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        PROFILE.len()
    );
    safari.read_buf(&mut Vec::with_capacity(4096)).await?;
    safari.write_all(&[head.as_bytes(), PROFILE].concat()).await
}

/// Answers for one minute: Safari asks again once the user allows the download.
pub(crate) async fn serve(app: &App) -> Result<()> {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let url = format!("http://{}/ifmobile.mobileconfig", server.local_addr()?);
    app.send(&Event::Open { url });
    let end = tokio::time::sleep(Duration::from_secs(60));
    tokio::pin!(end);
    loop {
        tokio::select! {
            () = &mut end => return Ok(()),
            safari = server.accept() => drop(tokio::spawn(answer(safari?.0))),
        }
    }
}
