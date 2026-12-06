//! PCのDiscordアプリにローカルRPC（名前付きパイプ）で接続し、
//! 自分がいるVCの参加者と発話状態を出来事（[`VoiceEvent`]）として受け取る。
//!
//! 使い方：[`spawn`] に保存場所と受け取り関数を渡す。受け取り関数は裏のスレッドから呼ばれる。
//! 戻り値の [`Handle`] を捨てると接続を止める。

mod client;
pub mod ipc;
pub mod model;
pub mod oauth;
pub mod store;

pub use client::{spawn, Handle};
pub use model::{Channel, Member, Status, User, VoiceEvent};
pub use store::{CredentialStore, Credentials};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("接続のエラー: {0}")]
    Io(#[from] std::io::Error),
    #[error("Discordが接続を閉じました（{code}）: {message}")]
    Closed { code: i64, message: String },
    #[error("Discordがエラーを返しました（{code}）: {message}")]
    Rpc { code: i64, message: String },
    #[error("Discordでの許可が得られませんでした: {0}")]
    AuthDenied(String),
    #[error("トークンの発行を断られました: {0}")]
    OAuthRejected(String),
    #[error("通信のエラー: {0}")]
    Network(String),
    #[error("Client ID と Client Secret が保存されていません")]
    NoCredentials,
    #[error("保存データのエラー: {0}")]
    Store(String),
    #[error("Discordからの応答が想定と違います: {0}")]
    Protocol(String),
}

impl Error {
    /// 利用者が設定を直すまで、つなぎ直しても無駄なもの
    pub fn is_fatal(&self) -> bool {
        match self {
            // 4000: Client IDが不正
            Error::Closed { code, .. } => *code == 4000,
            Error::AuthDenied(_) | Error::OAuthRejected(_) | Error::NoCredentials | Error::Store(_) => true,
            _ => false,
        }
    }
}
