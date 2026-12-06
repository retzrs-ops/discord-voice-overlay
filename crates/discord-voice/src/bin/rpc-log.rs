//! 手順1の確認用：Discordにつなぎ、VCの参加者と発話の出来事を時刻つきで表示する。
//!
//!   rpc-log           接続して表示する（初回は Client ID と Client Secret を聞く）
//!   rpc-log --reset   保存した Client ID・Secret・トークンを消す

use discord_voice::{spawn, CredentialStore, Credentials, Status, VoiceEvent};
use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::time::Instant;

fn main() {
    if let Err(e) = real_main() {
        eprintln!("エラー: {e}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<(), Box<dyn std::error::Error>> {
    let store = CredentialStore::default_location()?;

    if std::env::args().any(|a| a == "--reset") {
        store.delete()?;
        println!("保存していた Client ID・Client Secret・トークンを消しました。");
        return Ok(());
    }

    if store.load()?.is_none() {
        println!("Discord の開発者ページ（Developer Portal）で作ったアプリの情報を入力してください。");
        println!("（「OAuth2」の「リダイレクト」に http://127.0.0.1 を追加しておいてください）");
        print!("Client ID: ");
        io::stdout().flush()?;
        let mut id = String::new();
        io::stdin().lock().read_line(&mut id)?;
        // rpassword の案内表示は日本語が化けるので、案内は自分で出す
        print!("Client Secret（入力は表示されません）: ");
        io::stdout().flush()?;
        let secret = rpassword::read_password()?;
        let (id, secret) = (id.trim().to_string(), secret.trim().to_string());
        if id.is_empty() || secret.is_empty() {
            return Err("Client ID と Client Secret の両方が必要です".into());
        }
        store.save(&Credentials::new(id, secret))?;
        println!("暗号化して保存しました: {}", store.path().display());
    }

    println!("Enter キーで終了します。\n");
    let start = Instant::now();
    let mut names: HashMap<String, String> = HashMap::new();
    let mut speaking_since: HashMap<String, f64> = HashMap::new();

    let handle = spawn(store, move |ev| {
        let t = start.elapsed().as_secs_f64();
        let name = |names: &HashMap<String, String>, id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_string());
        let line = match ev {
            VoiceEvent::Status(s) => match s {
                Status::Connecting => "Discordに接続しています…".to_string(),
                Status::WaitingForApproval => "Discordアプリに許可の画面を出しました。「認証」を押してください".to_string(),
                Status::Ready { me } => format!("接続しました（{}）", me.username),
                Status::Disconnected { reason } => format!("切れました。5秒後につなぎ直します：{reason}"),
                Status::Stopped { reason } => format!("止まりました。設定を見直してください：{reason}"),
            },
            VoiceEvent::ChannelChanged(None) => {
                names.clear();
                speaking_since.clear();
                "VCにいません（全員消す）".to_string()
            }
            VoiceEvent::ChannelChanged(Some(c)) => {
                names.clear();
                speaking_since.clear();
                let mut s = format!("VC「{}」 参加者 {} 人", c.name, c.members.len());
                for m in &c.members {
                    names.insert(m.user_id.clone(), m.display_name.clone());
                    s += &format!("\n            ・{}（{}）{}{}", m.display_name, m.user_id, if m.bot { " [Bot]" } else { "" }, mute_mark(m.self_mute, m.self_deaf));
                }
                s
            }
            VoiceEvent::MemberJoined(m) => {
                names.insert(m.user_id.clone(), m.display_name.clone());
                format!("入室：{}（{}）{}", m.display_name, m.user_id, if m.bot { " [Bot]" } else { "" })
            }
            VoiceEvent::MemberUpdated(m) => {
                names.insert(m.user_id.clone(), m.display_name.clone());
                format!("状態：{}{}", m.display_name, mute_mark(m.self_mute || m.server_mute, m.self_deaf || m.server_deaf))
            }
            VoiceEvent::MemberLeft { user_id } => {
                speaking_since.remove(&user_id);
                format!("退室：{}", name(&names, &user_id))
            }
            VoiceEvent::SpeakingStart { user_id } => {
                speaking_since.insert(user_id.clone(), t);
                format!("▶ 喋り始め：{}", name(&names, &user_id))
            }
            VoiceEvent::SpeakingStop { user_id } => {
                let dur = speaking_since.remove(&user_id).map(|s| format!("（{:.2}秒）", t - s)).unwrap_or_default();
                format!("■ 喋り終わり：{}{}", name(&names, &user_id), dur)
            }
        };
        println!("[{t:8.3}s] {line}");
    });

    let mut buf = String::new();
    io::stdin().lock().read_line(&mut buf)?;
    drop(handle);
    Ok(())
}

fn mute_mark(mute: bool, deaf: bool) -> &'static str {
    match (mute, deaf) {
        (_, true) => " [スピーカーミュート]",
        (true, false) => " [マイクミュート]",
        _ => "",
    }
}
