//! Discordアプリとの接続口（名前付きパイプ）と、その上のやり取りの単位（フレーム）。
//!
//! フレームは「種類(u32 LE)・長さ(u32 LE)・JSON本文」の並び。

use serde_json::Value;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

pub const OP_HANDSHAKE: u32 = 0;
pub const OP_FRAME: u32 = 1;
pub const OP_CLOSE: u32 = 2;
pub const OP_PING: u32 = 3;
pub const OP_PONG: u32 = 4;

/// 1フレームの本文の上限。これを超えるものは壊れているとみなす。
const MAX_BODY: usize = 16 * 1024 * 1024;

/// `\\.\pipe\discord-ipc-0` から `-9` まで順に試し、最初につながったものを返す。
pub fn connect_pipe() -> io::Result<NamedPipeClient> {
    let mut last_err = None;
    for i in 0..10 {
        let name = format!(r"\\.\pipe\discord-ipc-{i}");
        match ClientOptions::new().open(&name) {
            Ok(pipe) => return Ok(pipe),
            Err(e) => last_err = Some(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "Discordの接続口が見つかりません（Discordアプリが起動していない可能性があります）: {}",
            last_err.map(|e| e.to_string()).unwrap_or_default()
        ),
    ))
}

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, op: u32, payload: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(payload)?;
    let mut buf = Vec::with_capacity(8 + body.len());
    buf.extend_from_slice(&op.to_le_bytes());
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(&body);
    w.write_all(&buf).await?;
    w.flush().await
}

pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<(u32, Value)> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head).await?;
    let op = u32::from_le_bytes(head[0..4].try_into().unwrap());
    let len = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
    if len > MAX_BODY {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("フレームが大きすぎます: {len} バイト")));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    let value = if body.is_empty() { Value::Null } else { serde_json::from_slice(&body)? };
    Ok((op, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn frame_roundtrip() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let payload = json!({"cmd": "DISPATCH", "evt": "READY", "data": {"v": 1, "名前": "テスト"}});
        write_frame(&mut a, OP_FRAME, &payload).await.unwrap();
        let (op, got) = read_frame(&mut b).await.unwrap();
        assert_eq!(op, OP_FRAME);
        assert_eq!(got, payload);
    }

    #[tokio::test]
    async fn rejects_huge_frame() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let mut head = Vec::new();
        head.extend_from_slice(&OP_FRAME.to_le_bytes());
        head.extend_from_slice(&(u32::MAX).to_le_bytes());
        a.write_all(&head).await.unwrap();
        let err = read_frame(&mut b).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
