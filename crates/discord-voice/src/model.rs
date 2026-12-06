//! 外へ渡す出来事と、参加者の情報。

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// DiscordのユーザーID。参加者はこれで区別する。
    pub user_id: String,
    pub username: String,
    /// 表示名（サーバーのニックネーム → グローバル表示名 → ユーザー名の順）
    pub display_name: String,
    /// アイコンのハッシュ。未設定なら None。
    pub avatar: Option<String>,
    pub bot: bool,
    pub self_mute: bool,
    pub self_deaf: bool,
    /// サーバー側でミュートされている
    pub server_mute: bool,
    pub server_deaf: bool,
}

impl Member {
    /// VOICE_STATE_* や GET_CHANNEL の voice_states の1件から作る。
    pub fn from_voice_state(v: &Value) -> Option<Self> {
        let u = &v["user"];
        let user_id = u["id"].as_str()?.to_string();
        let username = u["username"].as_str().unwrap_or("").to_string();
        let non_empty = |x: &Value| x.as_str().filter(|s| !s.is_empty()).map(str::to_string);
        let display_name = non_empty(&v["nick"])
            .or_else(|| non_empty(&u["global_name"]))
            .unwrap_or_else(|| username.clone());
        let vs = &v["voice_state"];
        let flag = |x: &Value| x.as_bool().unwrap_or(false);
        Some(Self {
            user_id,
            username,
            display_name,
            avatar: non_empty(&u["avatar"]),
            bot: flag(&u["bot"]),
            self_mute: flag(&vs["self_mute"]),
            self_deaf: flag(&vs["self_deaf"]),
            server_mute: flag(&vs["mute"]),
            server_deaf: flag(&vs["deaf"]),
        })
    }

    /// Discordアイコンの画像URL（未設定なら既定のアイコン）。
    pub fn avatar_url(&self, size: u32) -> String {
        match &self.avatar {
            // 動くアイコン（a_ で始まる）も png で頼むと静止画で返る
            Some(hash) => format!("https://cdn.discordapp.com/avatars/{}/{}.png?size={}", self.user_id, hash, size),
            None => {
                let idx = self.user_id.parse::<u64>().map(|id| (id >> 22) % 6).unwrap_or(0);
                format!("https://cdn.discordapp.com/embed/avatars/{idx}.png")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub user_id: String,
    pub username: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub guild_id: Option<String>,
    pub members: Vec<Member>,
}

impl Channel {
    pub fn from_value(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.to_string();
        let members = v["voice_states"]
            .as_array()
            .map(|a| a.iter().filter_map(Member::from_voice_state).collect())
            .unwrap_or_default();
        Some(Self {
            id,
            name: v["name"].as_str().unwrap_or("").to_string(),
            guild_id: v["guild_id"].as_str().map(str::to_string),
            members,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Discordアプリへ接続しようとしている
    Connecting,
    /// Discordアプリに許可の画面を出し、利用者の操作を待っている
    WaitingForApproval,
    /// 接続と認可が済んだ
    Ready { me: User },
    /// 切れた。少し待って自動でつなぎ直す
    Disconnected { reason: String },
    /// 設定を直さないと進めない（Client IDの誤り・許可の拒否など）。自動ではつなぎ直さない
    Stopped { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceEvent {
    Status(Status),
    /// 自分のいるVCが変わった。None はVCにいない（全員消す）。
    /// 中の members がその時点の参加者の全員。
    ChannelChanged(Option<Channel>),
    MemberJoined(Member),
    MemberUpdated(Member),
    MemberLeft { user_id: String },
    SpeakingStart { user_id: String },
    SpeakingStop { user_id: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn member_display_name_priority() {
        let v = json!({
            "nick": "サーバーでの名前",
            "user": {"id": "80351110224678912", "username": "nelly", "global_name": "Nelly", "avatar": "abc"},
            "voice_state": {"self_mute": true, "mute": false}
        });
        let m = Member::from_voice_state(&v).unwrap();
        assert_eq!(m.display_name, "サーバーでの名前");
        assert!(m.self_mute && !m.server_mute);

        let v2 = json!({"nick": null, "user": {"id": "1", "username": "u", "global_name": "G"}});
        assert_eq!(Member::from_voice_state(&v2).unwrap().display_name, "G");
        let v3 = json!({"user": {"id": "1", "username": "u"}});
        assert_eq!(Member::from_voice_state(&v3).unwrap().display_name, "u");
    }

    #[test]
    fn avatar_urls() {
        let mut m = Member::from_voice_state(&json!({"user": {"id": "80351110224678912", "username": "n", "avatar": "abc"}})).unwrap();
        assert_eq!(m.avatar_url(128), "https://cdn.discordapp.com/avatars/80351110224678912/abc.png?size=128");
        m.avatar = None;
        assert_eq!(m.avatar_url(128), format!("https://cdn.discordapp.com/embed/avatars/{}.png", (80351110224678912u64 >> 22) % 6));
    }

    #[test]
    fn channel_parse() {
        let v = json!({"id": "9", "name": "雑談", "guild_id": "7",
            "voice_states": [{"user": {"id": "1", "username": "a"}}, {"user": {"id": "2", "username": "b"}}]});
        let c = Channel::from_value(&v).unwrap();
        assert_eq!(c.members.len(), 2);
        assert_eq!(c.name, "雑談");
    }
}
