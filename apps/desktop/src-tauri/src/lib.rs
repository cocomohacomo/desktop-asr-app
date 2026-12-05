//! Tauri シェル。UI（ウェブビュー）とコアアクターを契約の型でつなぐだけにし、処理を持たない。

use std::sync::Arc;

use app_core::{Core, CoreHandle};
use contract::{Command, CommandResult, CoreEvent};
use tauri::State;
use tauri::ipc::Channel;

/// コアアクターへの窓口（アプリ全体で1つ）。
struct CoreState(Arc<CoreHandle>);

/// コアの契約バージョン。UIは自分の版と比べ、不一致なら警告する。
#[tauri::command]
fn contract_version() -> &'static str {
    contract::CONTRACT_VERSION
}

/// コマンドを実行して受理/拒否を返す。コアの処理を待つ間、非同期ランタイムを塞がない。
#[tauri::command]
async fn execute_command(
    state: State<'_, CoreState>,
    command: Command,
) -> Result<CommandResult, String> {
    let core = Arc::clone(&state.0);
    tauri::async_runtime::spawn_blocking(move || core.execute(command))
        .await
        .map_err(|e| e.to_string())
}

/// イベントを購読する。最初に文書全体が届き、以後は順に届く。
/// ウィンドウが閉じて送れなくなったら、コア側で購読を外す。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn subscribe_events(state: State<'_, CoreState>, on_event: Channel<CoreEvent>) {
    state
        .0
        .subscribe(Box::new(move |event| on_event.send(event.clone()).is_ok()));
}

/// アプリを起動する。
///
/// # Panics
/// Tauri の起動に失敗した場合。
pub fn run() {
    // 音声の取り込み（P2）・ASR連携（P3）までは、見本文書で骨格を動かす。
    let (document, speakers) = app_core::demo::document();
    let core = Core::new(document, speakers, Box::new(domain::RandomIdSource));

    tauri::Builder::default()
        .manage(CoreState(Arc::new(CoreHandle::spawn(core))))
        .invoke_handler(tauri::generate_handler![
            contract_version,
            execute_command,
            subscribe_events
        ])
        .run(tauri::generate_context!())
        .expect("アプリを起動できません");
}
