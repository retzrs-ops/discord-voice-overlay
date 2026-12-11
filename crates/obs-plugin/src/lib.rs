//! Discordボイスオーバーレイ（OBSプラグイン）
//!
//! - Discordの出来事は裏のスレッドで受け取り、発話は即座に共有の表へ、参加者の出入りはOBSの画面スレッドへ回す
//! - 画面スレッドで、参加者ごとのソースを対象シーンに自動で追加・削除する（manager）
//! - ソースは喋っている間だけ絵の切り替えと動きをつける（source）
//!
//! OBSに依存する部分は試験の時には組み込まない（試験の実行ファイルが obs.dll を要求しないように）。

pub mod anim;
pub mod config;
pub mod coords;
pub mod images;
pub mod layout;
pub mod outline;
pub mod persist;
pub mod profile;
pub mod usage;

#[cfg(not(test))]
mod dock;
#[cfg(not(test))]
mod ffi;
#[cfg(not(test))]
mod manager;
#[cfg(not(test))]
mod plugin;
#[cfg(not(test))]
mod source;
