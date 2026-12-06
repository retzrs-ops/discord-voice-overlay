//! 接続・認可・VCの追従をまとめて行う本体。
//!
//! 流れ：接続口を開く → 握手 → 認証（保存済みトークン → 更新 → Discordでの許可の順に試す）
//! → 選択中VCの変化を購読 → VCに入ったら、そのVCの入退室・状態・発話を購読。
//! 切れたら5秒待ってつなぎ直す。設定を直さないと進めないエラーなら止まって待つ。

use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;

use crate::ipc::{connect_pipe, read_frame, write_frame, OP_CLOSE, OP_FRAME, OP_HANDSHAKE, OP_PING, OP_PONG};
use crate::model::{Channel, Member, Status, User, VoiceEvent};
use crate::oauth::{self, TokenSet};
use crate::store::{CredentialStore, Credentials};
use crate::Error;

const SCOPES: [&str; 2] = ["rpc", "rpc.voice.read"];
const CHANNEL_EVENTS: [&str; 5] =
    ["VOICE_STATE_CREATE", "VOICE_STATE_UPDATE", "VOICE_STATE_DELETE", "SPEAKING_START", "SPEAKING_STOP"];
const RETRY_DELAY: Duration = Duration::from_secs(5);
/// 期限のこれだけ前から、トークンは切れたものとして扱う
const TOKEN_MARGIN_SECS: u64 = 60;

/// 接続の持ち手。捨てる（drop）と接続を止め、裏のスレッドの終わりを待つ。
pub struct Handle {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// 裏のスレッドで接続を始める。`on_event` はそのスレッドから呼ばれる。
pub fn spawn<F>(store: CredentialStore, on_event: F) -> Handle
where
    F: FnMut(VoiceEvent) + Send + 'static,
{
    let (tx, rx) = oneshot::channel();
    let thread = std::thread::Builder::new()
        .name("discord-voice".into())
        .spawn(move || {
            let mut emit = on_event;
            let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(e) => {
                    emit(VoiceEvent::Status(Status::Stopped { reason: format!("内部の準備に失敗しました: {e}") }));
                    return;
                }
            };
            rt.block_on(run(store, &mut emit, rx));
        })
        .expect("スレッドを作れません");
    Handle { stop: Some(tx), thread: Some(thread) }
}

async fn run<F: FnMut(VoiceEvent)>(store: CredentialStore, emit: &mut F, mut stop: oneshot::Receiver<()>) {
    loop {
        emit(VoiceEvent::Status(Status::Connecting));
        let in_channel = Cell::new(false);
        let mut tracked = |ev: VoiceEvent| {
            if let VoiceEvent::ChannelChanged(c) = &ev {
                in_channel.set(c.is_some());
            }
            emit(ev)
        };
        let result = tokio::select! {
            _ = &mut stop => return,
            r = connect_and_run(&store, &mut tracked) => r,
        };
        drop(tracked);
        if in_channel.get() {
            emit(VoiceEvent::ChannelChanged(None));
        }
        match result {
            Err(e) if e.is_fatal() => {
                emit(VoiceEvent::Status(Status::Stopped { reason: e.to_string() }));
                let _ = (&mut stop).await;
                return;
            }
            Err(e) => emit(VoiceEvent::Status(Status::Disconnected { reason: e.to_string() })),
            Ok(()) => emit(VoiceEvent::Status(Status::Disconnected { reason: "Discordとの接続が終わりました".into() })),
        }
        tokio::select! {
            _ = &mut stop => return,
            _ = tokio::time::sleep(RETRY_DELAY) => {}
        }
    }
}

async fn connect_and_run<F: FnMut(VoiceEvent)>(store: &CredentialStore, emit: &mut F) -> Result<(), Error> {
    let pipe = connect_pipe()?;
    Session::new(pipe).run(store, emit).await
}

struct Session<S> {
    io: S,
    /// 要求の応答を待つ間に届いた出来事
    pending: VecDeque<Value>,
    nonce: u64,
    channel: Option<String>,
    /// 自分のユーザーID（認証後に決まる）
    me: Option<String>,
}

fn is_channel_event(m: &Value) -> bool {
    m["evt"].as_str().is_some_and(|e| CHANNEL_EVENTS.contains(&e))
}

fn rpc_error(m: &Value) -> Error {
    Error::Rpc {
        code: m["data"]["code"].as_i64().unwrap_or(0),
        message: m["data"]["message"].as_str().unwrap_or("").to_string(),
    }
}

fn apply_tokens(creds: &mut Credentials, t: TokenSet) {
    creds.access_token = Some(t.access_token);
    if t.refresh_token.is_some() {
        creds.refresh_token = t.refresh_token;
    }
    creds.expires_at = t.expires_at;
}

async fn blocking<T, G>(f: G) -> Result<T, Error>
where
    G: FnOnce() -> Result<T, Error> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|e| Error::Network(e.to_string()))?
}

impl<S: AsyncRead + AsyncWrite + Unpin> Session<S> {
    fn new(io: S) -> Self {
        Self { io, pending: VecDeque::new(), nonce: 0, channel: None, me: None }
    }

    async fn run<F: FnMut(VoiceEvent)>(mut self, store: &CredentialStore, emit: &mut F) -> Result<(), Error> {
        let client_id = store.load()?.ok_or(Error::NoCredentials)?.client_id;
        self.handshake(&client_id).await?;
        let me = self.authenticate(store, emit).await?;
        self.me = Some(me.user_id.clone());
        emit(VoiceEvent::Status(Status::Ready { me }));

        self.request("SUBSCRIBE", json!({}), Some("VOICE_CHANNEL_SELECT")).await?;
        let current = self.request("GET_SELECTED_VOICE_CHANNEL", json!({}), None).await?;
        let id = current["id"].as_str().map(str::to_string);
        self.enter_channel(id, emit).await?;

        loop {
            let m = self.next_dispatch().await?;
            self.handle(m, emit).await?;
        }
    }

    async fn recv_frame(&mut self) -> Result<Value, Error> {
        loop {
            let (op, v) = read_frame(&mut self.io).await?;
            match op {
                OP_FRAME => return Ok(v),
                OP_PING => write_frame(&mut self.io, OP_PONG, &v).await?,
                OP_CLOSE => {
                    return Err(Error::Closed {
                        code: v["code"].as_i64().unwrap_or(0),
                        message: v["message"].as_str().unwrap_or("").to_string(),
                    })
                }
                _ => {}
            }
        }
    }

    /// 要求を送り、同じ nonce の応答を待つ。その間に届いた出来事は取っておく。
    async fn request(&mut self, cmd: &str, args: Value, evt: Option<&str>) -> Result<Value, Error> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        let mut payload = json!({ "cmd": cmd, "args": args, "nonce": nonce });
        if let Some(e) = evt {
            payload["evt"] = e.into();
        }
        write_frame(&mut self.io, OP_FRAME, &payload).await?;
        loop {
            let m = self.recv_frame().await?;
            if m["nonce"].as_str() == Some(nonce.as_str()) {
                if m["evt"] == "ERROR" {
                    return Err(rpc_error(&m));
                }
                return Ok(m["data"].clone());
            }
            if m["cmd"] == "DISPATCH" {
                self.pending.push_back(m);
            }
        }
    }

    async fn next_dispatch(&mut self) -> Result<Value, Error> {
        if let Some(m) = self.pending.pop_front() {
            return Ok(m);
        }
        loop {
            let m = self.recv_frame().await?;
            if m["cmd"] == "DISPATCH" {
                return Ok(m);
            }
        }
    }

    async fn handshake(&mut self, client_id: &str) -> Result<(), Error> {
        write_frame(&mut self.io, OP_HANDSHAKE, &json!({ "v": 1, "client_id": client_id })).await?;
        loop {
            let m = self.recv_frame().await?;
            if m["cmd"] == "DISPATCH" && m["evt"] == "READY" {
                return Ok(());
            }
            if m["evt"] == "ERROR" {
                return Err(rpc_error(&m));
            }
        }
    }

    async fn auth_with(&mut self, access_token: &str) -> Result<User, Error> {
        let data = self.request("AUTHENTICATE", json!({ "access_token": access_token }), None).await?;
        let u = &data["user"];
        Ok(User {
            user_id: u["id"].as_str().ok_or_else(|| Error::Protocol("AUTHENTICATE に user.id がありません".into()))?.to_string(),
            username: u["username"].as_str().unwrap_or("").to_string(),
        })
    }

    async fn authenticate<F: FnMut(VoiceEvent)>(&mut self, store: &CredentialStore, emit: &mut F) -> Result<User, Error> {
        let mut creds = store.load()?.ok_or(Error::NoCredentials)?;

        // 1. 保存済みのアクセストークン
        if let Some(tok) = creds.access_token.clone() {
            if creds.expires_at > oauth::now_secs() + TOKEN_MARGIN_SECS {
                match self.auth_with(&tok).await {
                    Ok(u) => return Ok(u),
                    Err(Error::Rpc { .. }) => creds.access_token = None,
                    Err(e) => return Err(e),
                }
            }
        }

        // 2. 更新用トークンで取り直す
        if let Some(rt) = creds.refresh_token.clone() {
            let (id, secret) = (creds.client_id.clone(), creds.client_secret.clone());
            match blocking(move || oauth::refresh(&id, &secret, &rt)).await {
                Ok(t) => {
                    let access = t.access_token.clone();
                    apply_tokens(&mut creds, t);
                    store.save(&creds)?;
                    return self.auth_with(&access).await;
                }
                // 更新用トークンが無効になった。許可を取り直す
                Err(Error::OAuthRejected(_)) => {
                    creds.clear_tokens();
                    store.save(&creds)?;
                }
                Err(e) => return Err(e),
            }
        }

        // 3. Discordアプリに許可の画面を出す
        emit(VoiceEvent::Status(Status::WaitingForApproval));
        let data = match self
            // redirect_uri は送らない（送ると拒否される）。ただしアプリ側に Redirects の登録が無いと
            // 「Missing redirect_uri」で拒否される（2026-12-06 実機で確認）
            .request("AUTHORIZE", json!({ "client_id": creds.client_id, "scopes": SCOPES }), None)
            .await
        {
            Ok(d) => d,
            Err(Error::Rpc { code, message }) => {
                let hint = if message.contains("Missing \"redirect_uri\"") {
                    " → Discord の開発者ページ（Developer Portal）の「OAuth2」の「リダイレクト」に http://127.0.0.1 が保存されていません。「変更を保存」を押したか確かめてください"
                } else {
                    ""
                };
                return Err(Error::AuthDenied(format!("{message}（{code}）{hint}")));
            }
            Err(e) => return Err(e),
        };
        let code = data["code"].as_str().ok_or_else(|| Error::Protocol("AUTHORIZE に code がありません".into()))?.to_string();
        let (id, secret) = (creds.client_id.clone(), creds.client_secret.clone());
        let t = blocking(move || oauth::exchange_code(&id, &secret, &code)).await?;
        let access = t.access_token.clone();
        apply_tokens(&mut creds, t);
        store.save(&creds)?;
        self.auth_with(&access).await
    }

    /// 自分のいるVCが変わった時：古いVCの購読をやめ、新しいVCを購読して参加者を取り直す。
    async fn enter_channel<F: FnMut(VoiceEvent)>(&mut self, new: Option<String>, emit: &mut F) -> Result<(), Error> {
        if new == self.channel {
            return Ok(());
        }
        // 古いVCについて取っておいた出来事は捨てる（新しいVCの参加者と混ざらないように）
        self.pending.retain(|m| !is_channel_event(m));
        if let Some(old) = self.channel.take() {
            for e in CHANNEL_EVENTS {
                match self.request("UNSUBSCRIBE", json!({ "channel_id": old }), Some(e)).await {
                    Ok(_) | Err(Error::Rpc { .. }) => {}
                    Err(err) => return Err(err),
                }
            }
        }
        match new {
            None => emit(VoiceEvent::ChannelChanged(None)),
            Some(id) => {
                // 先に購読してから参加者を取る（間の入退室を取りこぼさないため）
                for e in CHANNEL_EVENTS {
                    self.request("SUBSCRIBE", json!({ "channel_id": id }), Some(e)).await?;
                }
                let data = self.request("GET_CHANNEL", json!({ "channel_id": id }), None).await?;
                let ch = Channel::from_value(&data).ok_or_else(|| Error::Protocol("GET_CHANNEL の応答を読めません".into()))?;
                self.channel = Some(id);
                emit(VoiceEvent::ChannelChanged(Some(ch)));
            }
        }
        Ok(())
    }

    async fn handle<F: FnMut(VoiceEvent)>(&mut self, m: Value, emit: &mut F) -> Result<(), Error> {
        let evt = m["evt"].as_str().unwrap_or("");
        let data = &m["data"];
        if evt == "VOICE_CHANNEL_SELECT" {
            let id = data["channel_id"].as_str().map(str::to_string);
            return self.enter_channel(id, emit).await;
        }
        let Some(current) = self.channel.as_deref() else { return Ok(()) };
        match evt {
            "VOICE_STATE_CREATE" => {
                if let Some(mem) = Member::from_voice_state(data) {
                    emit(VoiceEvent::MemberJoined(mem));
                }
            }
            "VOICE_STATE_UPDATE" => {
                if let Some(mem) = Member::from_voice_state(data) {
                    emit(VoiceEvent::MemberUpdated(mem));
                }
            }
            "VOICE_STATE_DELETE" => {
                // 自分の退室は、VCを移った時に「前のVCから抜けた」知らせとして遅れて届く。
                // 自分がVCを抜けたことは VOICE_CHANNEL_SELECT で分かるので、ここでは無視する
                if let Some(uid) = data["user"]["id"].as_str().filter(|u| Some(*u) != self.me.as_deref()) {
                    emit(VoiceEvent::MemberLeft { user_id: uid.to_string() });
                }
            }
            "SPEAKING_START" | "SPEAKING_STOP" => {
                if data["channel_id"].as_str().is_some_and(|c| c != current) {
                    return Ok(());
                }
                if let Some(uid) = data["user_id"].as_str() {
                    let user_id = uid.to_string();
                    emit(if evt == "SPEAKING_START" {
                        VoiceEvent::SpeakingStart { user_id }
                    } else {
                        VoiceEvent::SpeakingStop { user_id }
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::DuplexStream;

    fn vs(id: &str, name: &str) -> Value {
        json!({ "nick": null, "user": { "id": id, "username": name }, "voice_state": { "self_mute": false } })
    }

    async fn reply(io: &mut DuplexStream, req: &Value, data: Value) {
        let m = json!({ "cmd": req["cmd"], "evt": null, "nonce": req["nonce"], "data": data });
        write_frame(io, OP_FRAME, &m).await.unwrap();
    }

    async fn dispatch(io: &mut DuplexStream, evt: &str, data: Value) {
        let m = json!({ "cmd": "DISPATCH", "evt": evt, "nonce": null, "data": data });
        write_frame(io, OP_FRAME, &m).await.unwrap();
    }

    /// 偽のDiscord。要求には自動で答え、GET_CHANNEL のあとに筋書きの出来事を送る。
    async fn fake_discord(mut io: DuplexStream) -> Vec<String> {
        let mut seen = Vec::new();
        let mut unsub = 0;
        loop {
            let Ok((op, req)) = read_frame(&mut io).await else { break };
            if op == OP_HANDSHAKE {
                dispatch(&mut io, "READY", json!({ "v": 1, "user": { "id": "100", "username": "me" } })).await;
                continue;
            }
            let cmd = req["cmd"].as_str().unwrap().to_string();
            seen.push(format!("{} {}", cmd, req["evt"].as_str().unwrap_or("")).trim().to_string());
            match cmd.as_str() {
                "AUTHENTICATE" => {
                    assert_eq!(req["args"]["access_token"], "tok");
                    reply(&mut io, &req, json!({ "user": { "id": "100", "username": "me" } })).await
                }
                "SUBSCRIBE" => reply(&mut io, &req, json!({ "evt": req["evt"] })).await,
                "GET_SELECTED_VOICE_CHANNEL" => {
                    reply(&mut io, &req, json!({ "id": "9", "name": "雑談", "voice_states": [vs("100", "me"), vs("200", "a")] })).await
                }
                "GET_CHANNEL" => {
                    reply(&mut io, &req, json!({ "id": "9", "name": "雑談", "voice_states": [vs("100", "me"), vs("200", "a")] })).await;
                    dispatch(&mut io, "SPEAKING_START", json!({ "user_id": "200", "channel_id": "9" })).await;
                    dispatch(&mut io, "SPEAKING_START", json!({ "user_id": "999", "channel_id": "8" })).await; // 別VC：無視される
                    dispatch(&mut io, "VOICE_STATE_CREATE", vs("300", "b")).await;
                    dispatch(&mut io, "SPEAKING_STOP", json!({ "user_id": "200" })).await;
                    dispatch(&mut io, "VOICE_STATE_DELETE", vs("300", "b")).await;
                    dispatch(&mut io, "VOICE_STATE_DELETE", vs("100", "me")).await; // 自分：無視される
                    dispatch(&mut io, "VOICE_CHANNEL_SELECT", json!({ "channel_id": null })).await;
                }
                "UNSUBSCRIBE" => {
                    reply(&mut io, &req, json!({ "evt": req["evt"] })).await;
                    unsub += 1;
                    if unsub == CHANNEL_EVENTS.len() {
                        // 少し待ってから閉じる（ChannelChanged(None) を出す時間を与える）
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        break;
                    }
                }
                other => panic!("想定外の要求: {other}"),
            }
        }
        seen
    }

    #[tokio::test]
    async fn follows_channel_and_speaking() {
        let dir = std::env::temp_dir().join(format!("dvo-client-test-{}", std::process::id()));
        let store = CredentialStore::new(dir.join("credentials.bin"));
        let mut c = Credentials::new("123", "secret");
        c.access_token = Some("tok".into());
        c.expires_at = oauth::now_secs() + 3600;
        store.save(&c).unwrap();

        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let server = tokio::spawn(fake_discord(server_io));
        let mut events = Vec::new();
        let result = Session::new(client_io).run(&store, &mut |e| events.push(e)).await;
        let seen = server.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        assert!(matches!(result, Err(Error::Io(_))), "最後は接続が切れて終わる: {result:?}");
        assert_eq!(seen.iter().filter(|s| s.starts_with("SUBSCRIBE ")).count(), 6);

        let summary: Vec<String> = events
            .iter()
            .map(|e| match e {
                VoiceEvent::Status(Status::Ready { me }) => format!("ready {}", me.user_id),
                VoiceEvent::ChannelChanged(Some(c)) => format!("channel {} {}", c.id, c.members.len()),
                VoiceEvent::ChannelChanged(None) => "channel none".into(),
                VoiceEvent::MemberJoined(m) => format!("join {}", m.user_id),
                VoiceEvent::MemberLeft { user_id } => format!("leave {user_id}"),
                VoiceEvent::SpeakingStart { user_id } => format!("start {user_id}"),
                VoiceEvent::SpeakingStop { user_id } => format!("stop {user_id}"),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            summary,
            ["ready 100", "channel 9 2", "start 200", "join 300", "stop 200", "leave 300", "channel none"]
        );
    }
}
