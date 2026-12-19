# 全コード5段階 Deep レビュー（2026-12-19）

## 0. レビュー概要

- 対象リポジトリ: `cocomohacomo/desktop-asr-app`
- 対象ブランチ: `main`
- 対象コミット: `6a82e78866c7bca850c76928aa4b1fe7333e5df1`
- 実施日: 2026-12-19
- 目的: 関数単位の正しさから、アーキテクチャ、UI、性能・安全性、ドキュメント・配布までを5段階で再点検し、次のリファクタ項目と受け入れ条件を定義する。
- 変更範囲: このレビューでは製品コードを変更していない。レビュー文書のみを追加する。

### 対象規模とレビューの限界

Git tree を再帰取得し、追跡対象 654 ファイルを棚卸しした。内訳は Rust 163、TypeScript/TSX 289、CSS 45、Markdown 72、その他（設定・CI・配布スクリプト・画像等）である。ツリーは `truncated=false`。

5段階で、既存の多段レビュー文書・受け入れ記録・CI失敗記録を照合し、重要経路の実装を関数単位で追跡した。特に Actor/EventPump、.vdoc の永続化、Tauri 境界、録音・再生、UI のセッションと起動イベント、書き出し、配布を重点確認した。

**このレビューは静的レビューであり、654 ファイルすべての全行を人手で逐語確認したという意味ではない。** 巨大な仕様書・生成物・第三者ライセンス・画像バイナリは全件の存在と構成を棚卸しし、実装上の判断は関連コードと既存テストを確認した。実機の音声デバイス、Windows WebView2、電源断、実配布 DLL の ABI、長時間負荷はこのレビュー環境から再実行していない。未検証事項は「要実機/計測」として分離した。

## 1. 5段階レビューの実施内容

### Stage 1: 関数・アルゴリズム・局所不変条件

確認対象:
- `crates/audio/src/playback.rs`: `Renderer::set_speed`、`set_range`、`render_stretched`、`render_linear`、`Stretch::best_match`
- `apps/desktop/src-tauri/src/launch_files.rs`: `vdoc_paths`、`LaunchFiles::push`、`forward`、`take_launch_files`
- `apps/desktop/src/app/transcriptExport.ts`: `escapeMarkdown`、`toMarkdown`、部分範囲の組み立て
- `apps/desktop/src-tauri/src/lib.rs`: コマンド境界、コマンド診断、購読配送
- 既存のグラフェム境界、CSV 安全化、編集差分、ASR lane の是正内容

観点:
- 状態変更時に関連キャッシュ・バッファ・カーソルが同時に無効化されるか
- 入力の境界値、空値、Unicode、複数行、異常なパスへの耐性
- エラー時の部分適用、リソース解放、結果の一貫性
- 既存テストが正常系だけでなく、状態遷移中の回帰を押さえているか

### Stage 2: アーキテクチャ・データフロー・並行性

確認対象:
- `crates/app-core` の Core / Actor / projection / recovery / recording / recognition
- `crates/events` の EventPump と generation 管理
- `crates/audio` の capture / playback / journal / gap sidecar
- `crates/vdoc` の open / save / revision / backup / recovery
- `crates/contract`、`packages/contract-ts`、Tauri IPC の契約境界
- shutdown、ASR spill/replay、複数ウィンドウ購読、起動時ファイル受け渡し

観点:
- 単一書込者の原則とスレッド所有権
- bounded queue と spill journal の上限、順序、終了条件
- イベント欠落・重複・古い generation の適用防止
- 保存成功と耐久性保証の区別
- UI と Core の状態同期、再接続・購読開始時の初期スナップショット

### Stage 3: UI・UX・アクセシビリティ・ライフサイクル

確認対象:
- `AppShell.tsx`、`MainEditor.tsx`、Backend 実装、document session / stream store
- 画面コンポーネント、キーボード/IME、設定、ホーム、ミニウィンドウ、閉じる確認
- 既存の UI/Core wiring review、UI state contract、Windows 実機記録

観点:
- 操作の受付・拒否・失敗が利用者に伝わるか
- IME composition と ASR Final、Undo/Redo、保存状態の競合
- 複数ウィンドウ・起動中のファイル関連付け・イベント購読の race
- キーボード、スクリーンリーダー、DPI、狭幅、フォーカス復帰
- 描画頻度、不要な購読、文書全体の再レンダー

### Stage 4: セキュリティ・堅牢性・性能・テスト・CI

確認対象:
- ファイル形式検証、CSV/Markdown 書き出し、外部 DLL/FFI、unsafe 実装
- メモリ・キュー・Undo 履歴・長文書編集・録音停止と復旧
- `.github/workflows`、preflight、stress/E2E、パッケージングスクリプト
- 既存の CI 失敗パターンと受け入れ計測

観点:
- 不正ファイル・巨大入力・パス・ZIP bomb・式注入・外部データ境界
- panic / poison / timeout / detach 時の資源寿命
- メモリ上限・バックプレッシャー・tail latency
- Linux/Windows の挙動差と、CI が実機保証を誤って代替していないか
- 回帰テストが修正対象の状態遷移を直接再現しているか

### Stage 5: ドキュメント・仕様・ADR・配布・製品整合性

確認対象:
- README、72 Markdown 文書、9 ADR、基本仕様、実装計画、性能・配布・受け入れ文書
- CI / Release workflow、ASR 同梱、ライセンス、SmartScreen、WebView2
- 製品名 VDoc Studio と開発名 desktop-asr-app の切り分け
- 過去レビューの指摘 ID と現行コード・再試験結果の突合

観点:
- 仕様と実装、受け入れ条件と実測値が一致しているか
- 「実装済み」「CI 通過」「実機合格」「出荷可能」が混同されていないか
- 過去の指摘が重複・陳腐化せず、現行の単一台帳に統合できるか
- Release 成果物と main のソース・モデル・ライセンスが一致するか

## 2. 新規リファクタ項目

### REV5-001: 再生速度変更時に未再生バッファを飛ばす可能性

- 重要度: **P1**
- 分類: 関数 / 音声再生 / データ整合性
- 対象: `crates/audio/src/playback.rs`
- 対象関数: `Renderer::render_stretched`、`Renderer::set_speed`
- 根拠:
  - `render_stretched` は `render_linear(STRETCH_FEED, ...)` で入力を先読みし、その間 `self.position` を進める。
  - 先読み済みだが未出力のサンプルは `Stretch` 内に残る。
  - `set_speed` は `self.stretch = None` とするが、`self.position` を実際の再生カーソルへ戻さない。
- 影響:
  - 再生中に速度を変更したとき、先読み済み未再生区間が破棄され、音声が前方へ飛ぶ可能性がある。
  - UI の再生位置と実際に聴いた位置がずれるおそれがある。
- 修正方針:
  1. 「読み込みカーソル」と「出力済み再生カーソル」を分離する。
  2. 速度変更時は出力済みカーソルを起点に Stretch を再初期化し、未再生分を再投入する。
  3. 再生中の速度変更を連続・連打した場合も位置が単調で、サンプルが飛ばない契約を明文化する。
- 受け入れ条件:
  - 0.5/1.5/2/3 倍を再生途中で切り替えても、出力に欠落・重複がない。
  - 変更前後の source position の誤差が定義した粒サイズ以内。
  - 速度変更の直前・直後の波形と再生位置を検査する回帰テストを追加する。
- 状態: 静的レビューで疑義を確認。回帰テスト・実音声で要検証。

### REV5-002: 再生範囲変更時に旧 Stretch バッファが残る

- 重要度: **P1**
- 分類: 関数 / 音声再生 / 範囲制約
- 対象: `crates/audio/src/playback.rs`
- 対象関数: `Renderer::set_range`
- 根拠:
  - 範囲を更新しても、現在位置が新しい範囲内で `restart=false` の場合、`stretch` を無効化しない。
  - 旧範囲を前提に作られた `Stretch::input` / `output` が残り得る。
- 影響:
  - ループ範囲・選択範囲を再生中に変更した際、新しい範囲外の先読み音声が再生される可能性がある。
- 修正方針:
  - 範囲の start/end/looping が変わった場合は Stretch と関連バッファを必ず再構築する。
  - 再生位置は新範囲内にクランプし、保持する場合は未再生バッファを新しい境界で作り直す。
- 受け入れ条件:
  - 再生中に範囲を前後・短縮・拡張・looping 切替しても、新範囲外の音声を出力しない。
  - 旧範囲の末尾を跨ぐ未再生出力が残らないことをテストする。
- 状態: 静的レビューで疑義を確認。境界・ループの回帰テストが必要。

### REV5-003: .vdoc 起動イベントの購読開始 race

- 重要度: **P1**
- 分類: UI / IPC / 起動ライフサイクル
- 対象:
  - `apps/desktop/src/app/AppShell.tsx` の `takeLaunchFiles` effect
  - `apps/desktop/src/backend/tauriBackend.ts` の `onOpenFiles`
  - `apps/desktop/src-tauri/src/launch_files.rs` の `forward`
- 根拠:
  - UI effect は最初に `openPending()` を呼び、その後 `onOpenFiles` を登録する。
  - `onOpenFiles` は Tauri の `listen()` を非同期に開始し、登録完了を呼び出し元へ返さない。
  - 初回 `takeLaunchFiles` の取得後、listener 登録完了前に二重起動から `open-files` が届くと、キューにはパスが入るがイベントを取り逃す可能性がある。
- 影響:
  - Explorer から起動中のアプリへ渡した .vdoc が、その場では開かれず、次のイベントまで保留される可能性がある。
- 修正方針:
  1. イベント購読が成立した後に pending queue を drain する順序に変更する。
  2. 購読成立前のイベントも queue に保持し、購読後の初回 drain で必ず拾う。
  3. 受信中に drain と追加 push が競合しても、取りこぼしがないことをテストする。
- 受け入れ条件:
  - 起動直後の任意タイミングで二重起動を連打しても、受け取った最後の対象ファイルが必ず開く。
  - 初回 drain / listener registration / push の順序を制御するテストを追加する。
- 状態: コード上の非同期順序から race を確認。実機再現の有無にかかわらず順序を構造的に解消する。

### REV5-004: Markdown エスケープが複数行の2行目以降に適用されない

- 重要度: **P2**
- 分類: 関数 / 書き出し / データ表示
- 対象: `apps/desktop/src/app/transcriptExport.ts`
- 対象関数: `escapeMarkdown`、`toMarkdown`
- 根拠:
  - 行頭記号を逃がす正規表現が `^` のみで、複数行の各行を対象にする `m` フラグがない。
  - 本文・見出し・メモに改行が含まれると、2 行目以降が Markdown の見出し・リスト・引用として解釈され得る。
- 影響:
  - 「記号は文字のまま残す」という書き出し仕様を満たさず、利用者の本文が意図しない Markdown 構造に変わる。
- 修正方針:
  - 行単位でエスケープする。CRLF/LF、空行、先頭空白、番号付きリスト、引用、見出しを含む複数行ケースを定義する。
  - Markdown のブロック構文だけでなく、インライン構文とコードフェンスの扱いを明確化する。
- 受け入れ条件:
  - `\n# 見出し`、`\n- 箇条書き`、`\n> 引用`、`\n1. 番号` が利用者の本文として文字表示される。
  - 見出し・話者・メモ・本文の複数行 fixture を追加する。
- 状態: コードから確認済み。修正可能。

### REV5-005: LaunchFiles の保留キューに上限・重複制御がない

- 重要度: **P2**
- 分類: アーキテクチャ / メモリ / IPC
- 対象: `apps/desktop/src-tauri/src/launch_files.rs`
- 根拠:
  - `LaunchFiles` は `Mutex<Vec<String>>` で、`push` に件数・総バイト数の上限がない。
  - UI が未起動・listener race・長時間ブロック中に二重起動イベントが連続すると、パスが蓄積する。
  - `AppShell` は受信後 `paths.at(-1)` のみを開くため、複数指定時の残りは drain と同時に捨てられる（「最後の1件のみ」は現仕様）。
- 影響:
  - 異常な大量起動イベントでメモリが増える。複数ファイル選択時に最後以外を開かない仕様が利用者に分かりにくい。
- 修正方針:
  - 最大件数・最大 UTF-8 バイト数・重複排除を定義する。
  - 「最後の1件のみ」を製品仕様として明記するか、複数ファイルを順番に開くキューへ変更する。
  - Mutex poison 時の扱いを明示し、無言で push を捨てない。
- 受け入れ条件:
  - キュー上限を超えた場合の通知または明示的な置換規則がある。
  - 同一パスの重複起動を抑止し、複数ファイルの仕様テストがある。
- 状態: 上限未定義を確認。通常運用での影響度は低く、P2。

### REV5-006: 録音デバイスの timeout 後に worker を detach する資源寿命

- 重要度: **P2**
- 分類: アーキテクチャ / 並行性 / リソース管理
- 対象: `crates/audio/src/recorder.rs` の `join_within` と capture worker
- 根拠:
  - timeout を超えた worker は join せず関数から戻るため、OS/driver 呼び出しが永久に戻らない場合はスレッドと stream が残る。
  - shared stopped flag による停止要求は出すが、OS 側が応答しない worker の終了を保証できない。
- 影響:
  - デバイス障害が繰り返される環境では、孤立 worker / stream が累積し、デバイス再オープンや終了処理へ影響する可能性がある。
- 修正方針:
  - detached worker 数・経過時間・デバイス識別子を診断可能にする。
  - 1 デバイスにつき孤立 worker を最大 1 つに制限し、再オープン前に回復状態を確認する。
  - OS API のキャンセル・stream drop の安全性を確認し、回復不能時は明示的にデバイスを利用不可とする。
- 受け入れ条件:
  - stop timeout を繰り返す障害注入で worker 数とハンドル数が増え続けない。
  - 正常復帰後にデバイスを再利用できる。
- 状態: timeout 設計のトレードオフ。Windows 実機/障害注入が必要。

### REV5-007: コマンド診断で command 全体の Debug 文字列を生成している

- 重要度: **P2**
- 分類: 関数 / 性能 / プライバシー境界
- 対象: `apps/desktop/src-tauri/src/lib.rs` の `execute_command`
- 根拠:
  - `format!("{command:?}")` でコマンド全体を Debug 文字列へ変換し、その先頭部分だけを command kind として使う。
  - 本文編集・置換などの大きな payload を持つコマンドでは、診断名を得るだけのために本文全体を追加確保・走査する。
  - 文字列自体はログへ渡していないが、一時的な複製は不要。
- 影響:
  - 大きな編集 payload で余計な CPU/メモリを消費する。本文を含む一時文字列を作る必要がなく、診断処理の責務も不明瞭。
- 修正方針:
  - `Command` に軽量な `kind()` / `as_str()` を実装するか、enum variant を直接 match して静的文字列を返す。
- 受け入れ条件:
  - payload の Debug 文字列を生成せず、既存ログの分類・テスト結果が変わらない。
  - 大きな InsertText / Replace payload で追加 allocation がないことを確認する。
- 状態: コードから確認済み。修正可能。

## 3. 既存課題の再確認・統合

以下は新規指摘ではなく、過去レビューで検出され、現時点では実装済み・計測待ち・実機待ちとして管理すべき項目。重複起票しない。

| 項目 | 現在の扱い | 次に必要なこと |
|---|---|---|
| ASR lane receipt metadata の増大 / Actor lane の公平性（GPT-REV-001/002） | 既存レビューで修正済みと記録 | 長時間・高負荷で queue / receipt の上限と latency を計測 |
| EventPump shutdown の capacity と producer 解放（GPT-REV-003） | 停止中の待ち時間上限・超過統計を追加済み | stalled UI + shutdown + journal replay の組合せ stress |
| .vdoc fingerprint / chunk diff / undo heap accounting | 既存レビューで修正済みまたは計測で据置 | 大規模文書で RSS・編集 tail latency を再測定 |
| Windows .gaps parent directory durability（ROBUST-004） | Windows FlushFileBuffers を試み、成功/未確認を区別 | Windows VM の電源断・強制終了障害注入。Confirmed と Unconfirmed の境界を検証 |
| ASR DLL ABI / NativeSamples / VoiceprintStore unsafe Send/Sync | 静的検査・既存テストあり | 配布 DLL の全 ABI 呼出し、thread lifecycle、二重解放/解放漏れを Windows 実機で検証 |
| 10 万発話編集の応答時間 | Windows i5-10310U で中央値約 405 ms と記録 | 製品想定は約 1 万発話前後と明記。10 万発話をサポート要件にするならアルゴリズム改善 |
| ミニウィンドウの全 DocumentSnapshot 購読（MW-001） | 現状規模では据置 | 数万発話で CPU/RSS/IPC payload を比較し、軽量購読を判断 |
| Windows 実機の再試験 | 旧コミットで FAIL 10 件。後続コミットで複数是正 | `cursor-remaining-verification-2026-12-19.md` の是正後再試験表を完了し、結果を追記 |
| NOTIF-001 / UX-002 | 情報・確認待ち | 対象 OS と ZIP/インストール版で再確認。重複通知は表示仕様を決定 |

## 4. 5段階の総合判定

| Stage | 判定 | コメント |
|---|---|---|
| 1. 関数・アルゴリズム | **要リファクタ** | 再生の速度・範囲変更時の Stretch 状態、Markdown 複数行 escape を優先 |
| 2. アーキテクチャ・データフロー | **要リファクタ** | .vdoc 起動イベントの購読 race と保留キュー上限、録音 worker timeout 後の資源寿命 |
| 3. UI・UX | **要リファクタ** | 起動時ファイル受け渡し race を解消。既存の UI wiring 修正は再試験で確認 |
| 4. セキュリティ・性能・テスト | **条件付き** | CSV 安全化・ZIP 検査等は既存修正を維持。新しい再生/起動競合テストを追加。Windows 実機の再試験が未完了 |
| 5. ドキュメント・配布 | **要更新** | 最新コミット基準の再試験結果、製品名変更後の表示、Release 成果物の ASR 同梱を一つの正本へ集約 |

## 5. 優先実装順

1. **P1: REV5-001 / REV5-002** 再生速度・範囲変更時のカーソル/バッファ整合性。
2. **P1: REV5-003** .vdoc 起動イベントの購読 race。
3. **P2: REV5-004** Markdown 複数行エスケープ。
4. **P2: REV5-007** command kind 取得時の Debug 全文生成を除去。
5. **P2: REV5-005 / REV5-006** 起動ファイル queue 上限と録音 worker の孤立管理。
6. 既存の Windows 実機再試験を並行し、修正後の Release 成果物で P1 の再試験を完了する。
7. 既存の ASR ABI・電源断・長時間負荷の試験を、実機証跡とともに完了する。

## 6. 実装前レビューと CI の必須条件

- 変更前に対象関数の不変条件と状態遷移をテストで固定する。
- 修正後は変更箇所だけでなく、Rust workspace / Frontend の全テストを実施する。
- Rust: `cargo fmt --all --check`、`cargo clippy --workspace --all-targets --all-features --locked`、`cargo test --workspace --all-features --locked`。
- Frontend: `pnpm typecheck`、`pnpm test`、`pnpm build`。
- `bash tools/check-no-network.sh` と第三者ライセンス検査を実行する。
- GitHub Actions の Linux Rust / Windows Rust / Frontend の全 job が、対象 head SHA で成功することを確認する。
- CI green は実機合格を意味しない。Windows の録音・WebView2・インストーラー・.vdoc 関連付け・電源断は別途実機証跡を残す。

## 7. 参照した既存資料

- `docs/product-acceptance-2026-12-19.md`
- `docs/product-review-ui-core-wiring-2026-12-19.md`
- `docs/cursor-remaining-verification-2026-12-19.md`
- `docs/core-multistage-review-2026-12-17.md`
- `docs/gpt-three-pass-product-review-2026-12-18.md`
- `docs/gpt-product-review-remediation-2026-12-17.md`
- `docs/product-level-refactor-execution-plan.md`
- `docs/ui-state-contract.md`
- `docs/ci-failure-patterns-and-preflight.md`
- `docs/distribution-refactor-2026-12-19.md`
- `docs/distribution.md`
- `docs/adr/0001-tech-stack.md`〜`0009-edit-recovery-journal.md`

## 8. この文書の扱い

本書は 2026-12-19 の `main`（`6a82e78866c7bca850c76928aa4b1fe7333e5df1`）を基準とするレビュー記録である。後続の実装・再試験では、各 REV5 ID を「未着手 / 実装中 / CI 済み / 実機済み / 却下（理由）」で更新し、単にコードが変更されたことを完了条件にしない。

## 9. 是正状況（2026-12-19 更新）

| ID | 状態 | 是正内容 |
| --- | --- | --- |
| REV5-001 | CI 済み（実機待ち） | 再生中の速度変更で、WSOLA に溜まった未再生入力分だけ再生位置を戻してから切り替える（`rewind_unplayed`）。速度が同じなら何もしない。音の続きから再開することをテストで固定。 |
| REV5-002 | CI 済み（実機待ち） | 再生範囲の変更時も同様に未再生入力を捨てて位置を戻し、範囲の開始より前には戻さない。縮めた範囲の外を鳴らさないことをテストで固定。 |
| REV5-003 | CI 済み（実機待ち） | `onOpenFiles` は購読の登録完了後に一度ハンドラを呼び、登録前に届いた起動ファイルを取りこぼさない。登録失敗時も有効なら一度呼ぶ。`tauriBackend.test.ts` を追加。 |
| REV5-004 | CI 済み（実機待ち） | Markdown 書き出しのエスケープを全行の行頭（見出し・引用・リスト・番号付きリスト・水平線）と `` \ ` * _ [ ] < > \| ~ `` に広げた。複数行のテストを追加。 |
| REV5-005 | CI 済み（実機待ち） | 起動時に開くファイルの待ち行列は重複を末尾へ寄せ、最新 16 件に制限。Mutex の poison でも継続。「最後の 1 件を開く」動作を文書化。 |
| REV5-006 | CI 済み（実機待ち） | 閉じきれなかった録音デバイスのスレッドを全体で数え（デバイス別ではなくアプリ全体で 2 本まで）、超えたら再起動を促して新しい録音を断る。終わったスレッドは回収する。 |
| REV5-007 | CI 済み（実機待ち） | コマンド失敗のログにはコマンドの種類名だけを残し、本文・パスなどの引数は出さない。 |

あわせて、録音テストの一時ファイルが PID 再利用で前回の `.gaps` を引き継ぎ、まれに失敗する問題を直した（テスト専用）。
