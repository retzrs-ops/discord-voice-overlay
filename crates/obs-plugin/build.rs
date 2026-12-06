//! 設定ドック（C++/Qt）をビルドして静的ライブラリにする。
//!
//! Qt の開発用ファイル（ヘッダと .lib）は OBS 公式の obs-deps の qt6 を展開したフォルダを使う。
//! 場所は環境変数 `DVO_QT_DIR`（既定 `C:\t\deps\qt`）。無ければドック無しでビルドする（`cargo test` 用）。
//! 実行時の Qt の dll は OBS 本体のものを使うので、同梱しない。

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=cpp/dock.cpp");
    println!("cargo:rerun-if-env-changed=DVO_QT_DIR");
    println!("cargo:rustc-check-cfg=cfg(dvo_dock)");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let qt = PathBuf::from(std::env::var("DVO_QT_DIR").unwrap_or_else(|_| r"C:\t\deps\qt".to_string()));
    if !qt.join("include").join("QtWidgets").join("QWidget").exists() {
        println!("cargo:warning=Qt が見つからないため、設定ドックなしでビルドします（DVO_QT_DIR={}）", qt.display());
        return;
    }

    let inc = qt.join("include");
    cc::Build::new()
        .cpp(true)
        .file("cpp/dock.cpp")
        .include(&inc)
        .include(inc.join("QtCore"))
        .include(inc.join("QtGui"))
        .include(inc.join("QtWidgets"))
        .std("c++17")
        .flag("/utf-8")
        .flag("/Zc:__cplusplus")
        .flag("/permissive-")
        .define("UNICODE", None)
        .define("_UNICODE", None)
        .define("NOMINMAX", None)
        .define("QT_NO_DEBUG_OUTPUT", None)
        .compile("dvo_dock");

    println!("cargo:rustc-link-search=native={}", qt.join("lib").display());
    for lib in ["Qt6Widgets", "Qt6Gui", "Qt6Core"] {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
    println!("cargo:rustc-cfg=dvo_dock");
}
