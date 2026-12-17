# スタンドアロンアプリ化までの作業プラン（2026-12-17）

GPT 側のコア作業（`docs/core-multistage-review-2026-12-17.md`, e1b67cd）を Claude が引き継ぎ、UI とコアを一体で進める。
この文書は「配布物を入れて（または ZIP を展開して）起動するだけで、ネットワークなし・環境変数なしで録音〜文字起こし〜編集〜保存〜書き出しまで完結する Windows デスクトップアプリ」をゴールに、残作業を並べる。

## ゴール（スタンドアロンの定義）

1. **単体で動く**: インストーラ（NSIS）またはインストール不要版（ZIP）だけで起動。ASR の DLL・モデル・設定を同梱し、環境変数・別途のランタイム（VC++ 等）を要らない。WebView2 は OS に入っているものを使う（Windows 11・更新済みの Windows 10・Microsoft 365 Apps のある PC には入っている）。無い PC では NSIS のブートストラッパーがインストール時に取りに行く（通信が要る）。完全オフラインの PC には WebView2 Runtime のオフラインインストーラを別に配る（GPT-REV-008。2026-12-18 に「通常版のみ・同梱しない」と決定）。
2. **外部送信なし**: `tools/check-no-network.sh` が通り、アプリが通信しない。
3. **主要フローが本番 Backend で完結**: 取り込み・録音 → 文字起こし → 編集 → 保存・開き直し → 書き出し（テキスト・字幕・Word・CSV・音声）。UI の Mock にしか無い機能を残さない。
4. **データを失わない**: 保存・復旧・異常終了・ディスク満杯で原本音声と保存済み .vdoc を壊さない（AT-001〜025）。
5. **検証の記録がある**: Windows 実機での受入と性能の記録（コード・CI の成功と分けて扱う）。

## 現状（2026-12-17）

| 区分 | 状態 |
|---|---|
| 配布の仕組み | 済み。`stage-asr*.sh/ps1`・`tauri.asr.conf.json`・`pack-portable*.sh/ps1`。Linux の .deb は e2e 合格、Windows はクロスで NSIS・ZIP を作れるが **Windows 実機は未確認**（`docs/distribution.md`） |
| ASR 同梱の探し方 | 済み。実行ファイル隣 `asr\` → リソース `asr\`。DLL は `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` |
| 持ち運び版のデータ置き場 | 済み。隣の `data\` を使う |
| UI | v3.0 レイアウト・設定一本化・検索・書き出し UI・ファイル選択ウィンドウ（Mock）まで済み |
| コアの残課題 | `core-multistage-review-2026-12-17.md` の PERF-003・MEM-002・PERF-002・ROBUST-001/003/004・TYPE-001/002・ABI-001・PERF-004/005 |
| CI | Ubuntu Rust・Windows Rust・Frontend（`.github/workflows/ci.yml`）。**Windows の配布物は CI で作っていない** |

## 作業の流れ（ワークストリーム）

### W1. 本番 Backend の機能の穴を埋める（UI が Mock でしか使えない機能）

| ID | 内容 | 変更範囲 | 完了条件 |
|---|---|---|---|
| W1-1 | 書き出しのファイル書き込み: Tauri コマンド `write_export_file(path, bytes)`（書き先は保存ダイアログで選んだパスだけ。一時ファイル→rename で原子的に）と、保存ダイアログの種類 `exportFile`（拡張子フィルタを渡す） | `src-tauri/src/lib.rs`, `tauriBackend.ts` | Tauri で保存先を選んで書ける。ダウンロードへのフォールバックは開発用だけ |
| W1-2 | 音声の書き出し `ExportAudio { path }`（原本の WAV を書き出す。取り込みが WAV 以外なら派生 PCM から WAV を作る） | contract・app-core・audio・UI | 書き出した WAV の長さ・サンプル数が原本と一致（テスト）。UI の WAV 選択肢を有効化 |
| W1-3 | 発話（セグメント）境界の時刻移動 `MoveSegmentBoundary { segmentId, to }`（隣り合う 2 発話の境界。チャンク内に限る、文字の時刻と speaker span を保つ） | contract・domain・editing・UI | 境界値・ロック・Undo のテスト。UI はタイムラインの発話の帯の境目をドラッグ／キーで |
| W1-4 | Tauri 版でのアプリ内ファイル選択ウィンドウは使わない（OS のダイアログ）。`choosePaths` が未知の種類でエラーにならないよう `exportFile` を足すのは W1-1 で | — | — |

### W2. コアの残課題（`core-multistage-review-2026-12-17.md` の順）

1. **PERF-003** EditSession の scope を変更時に計算して保持（読み取りで差分を再計算しない）
2. **MEM-002** EventPump の無界キュー: Partial は合流（最新だけ）、Final 等は欠落させない。上限と、上限に達したときの動き（producer を待たせる／スプール）を設計してから実装
3. **ROBUST-003** ASR worker の起動失敗を panic でなくエラーに
4. **TYPE-001/002** Recovery lifecycle の enum 化、u64 と TS number の契約（UI 側の型も同じコミットで直す）
5. **ABI-001** ASR DLL の ABI 版・構造体サイズの検査
6. **ROBUST-001** .vdoc の外部更新検知（size/mtime に加えて内容の指紋）
7. **PERF-002/004/005** 計測を先に（数値なしに変えない）
8. **ROBUST-004** Windows のディレクトリ耐久性（実機の障害注入が要る → W4）

### W3. 配布物を作る・整える

| ID | 内容 | 完了条件 |
|---|---|---|
| W3-1 | **リリース用 CI**（手動実行 / タグ）: Windows ランナーで ASR 一式を集め（`stage-asr.ps1`）、NSIS と ZIP を作って成果物に置く。ASR の配布物の取得元（sherpa-embed-asr のリリース）を決める | タグで NSIS・ZIP が成果物に出る |
| W3-2 | 版番号の一本化（`tauri.conf.json`・`Cargo.toml`・`package.json`）と「このアプリについて」（版・ASR の版・同梱モデル・ライセンス） | 設定の「データの管理」等から版とライセンスを見られる |
| W3-3 | 同梱物のライセンス表記（ONNX Runtime・sherpa-onnx・各モデル）を `asr\licenses` とアプリ内で | 一覧に漏れがない |
| W3-4 | 初回起動の確認: ASR の同梱が欠けている・壊れているときに、編集はできて認識はできないことを分かる文で示す（`asr_bundle_check` 相当） | 欠けた ZIP で起動して案内が出る |
| W3-5 | 署名（コード署名証明書）と SmartScreen 対策、更新の配り方（自動更新はしない＝外部送信なし。新版は上書きインストール／ZIP 差し替え） | **証明書の用意は利用者の判断**。署名なしで出す場合の案内を README に |
| W3-6 | アンインストール時のユーザーデータの扱い（残す既定・消す選択）と、上書き更新でデータを消さないこと（AT-025） | NSIS で確認 |

### W4. 検証（実機。コードの完了と分ける）

- Windows 実機の受入（`docs/distribution.md`「実機で確かめること」、`docs/cursor-real-device-verification-plan.md`）
- AT-001〜025、長時間録音・ディスク満杯・強制終了・復旧
- 性能: 10k/100k 発話の編集・メモリ、長時間音声の RTF（MEM-001/003 の計測を含む）
- 実施は Cursor（Windows 実機）。結果を記録に残し、未実施は未完了とする

## 実装の順番（このセッションから）

| 段 | 内容 | 理由 |
|---|---|---|
| 1 | W2-1 PERF-003 | 小さく閉じていて、編集の応答に効く |
| 2 | W1-1 書き出しの書き込み（Tauri） | 本番で書き出しが保存先を選べない穴をふさぐ |
| 3 | W1-2 ExportAudio | 書き出しの残り（音声） |
| 4 | W2-3 ROBUST-003 | 起動失敗で落ちない |
| 5 | W2-2 MEM-002 | 設計を文書にしてから実装（Final 欠落ゼロの試験つき） |
| 6 | W1-3 MoveSegmentBoundary | 契約・ドメイン・UI にまたがるので単独で |
| 7 | W2-4〜6 型契約・ABI・外部更新検知 | |
| 8 | W3-1〜4 リリース CI・版・ライセンス・同梱チェック | |
| 9 | W2-7 計測と最適化、W3-5/6、W4 | 実機・証明書など外部の用意が要る |

各段は「現状確認 → 再現テスト → 実装 → fmt / Clippy / テスト（Rust・Frontend）→ main へ → CI（Ubuntu・Windows・Frontend）確認 → この文書と課題文書の状態を更新」。CI が skipped・cancelled のものは成功扱いにしない。

## 決めたこと（2026-12-18）

- コード署名証明書は用意しない。署名なしで配り、`SHA256SUMS.txt` と SmartScreen の案内（`distribution.md`）で補う。
- WebView2 は同梱しない（通常版のインストーラだけを作る。`downloadBootstrapper`）。同梱版は 461 MiB になり、WebView2 はほとんどの PC にすでにあるため。
- リポジトリのシークレット `ASR_REPO_TOKEN` を登録して、リリース CI を動かす（登録は利用者。GitHub の Settings → Secrets and variables → Actions）。

## 決めていないこと（利用者の判断が要る）

- モデルを本体と別に配るか（インストーラは約 180 MB）
- 英語モデルを同梱するか（任意機能、+数十 MB）
- 対応 OS を Windows 10/11 x64 に絞るか（macOS・Linux は .deb の e2e のみ）

## 気づいたこと（作業中）

- 2026-12-17: main の CI（Ubuntu Rust）が 4f29ae6 から失敗していた。原因は外部送信の検査が Word 書き出しの XML 名前空間 URI を通信とみなしたこと。検査の除外に `schemas.openxmlformats.org` を足して解消（7f1cc4a）。
- 2026-12-17: 実機 e2e（`tools/e2e/smoke.mjs`）が UI の変更（取り込み画面・アイコンのボタン・段落表示）に追従していなかったので直した。インストール済みの .deb の ASR は古い版で、アプリが ABI の不一致（`AsrEvent` 248 < 256 バイト）を検出して認識を止める。**配布物を作り直すときは ASR を今の版で集め直すこと**（W3-1 のリリース CI で版をそろえる）。

## 進捗

| 段 | 状態 | コミット | 残る確認 |
|---|---|---|---|
| 1 PERF-003 | 実装済み | 96ca292 | 実データ規模の応答時間 |
| 2 W1-1 | 実装済み、Linux 実機 e2e 合格 | 7e8e448 | Windows 実機で保存ダイアログ・日本語パス |
| 3 W1-2 | 実装済み、Linux 実機 e2e 合格（原本 WAV とバイト一致） | b2244b7 | 圧縮音声・録音からの変換を実機で、長時間音声の書き出し時間 |
| 4 ROBUST-003 | 実装済み | 033b5f6 | — |
| 5 MEM-002 | 実装済み（設計は core-multistage-review の進捗節） | 13d7b57 | UI 遅延時の滞留・取りこぼし音声を実機で |
| 6 W1-3 | 実装済み（契約 0.32.0） | 4154e30 | Tauri 実機でドラッグ・Undo、文字時刻のある実データで拒否の出方 |
| 7 型・ABI・外部更新 | 実装済み（契約 0.33.0） | c52012e | 配布 DLL での版照合、Windows・ネットワークドライブでの外部更新検知 |
| 8 リリース CI 等 | 実装済み（`release.yml`・`check-version.sh`・`third-party-notices.mjs`・「このアプリについて」・ASR 欠損の案内） | 61afb4f | リリース CI の初回実行（シークレット `ASR_REPO_TOKEN` の登録が要る）、欠けた ZIP での起動確認 |
| 9 計測・署名・実機 | 計測と配布の整備は実装済み。実機（W4）は Cursor の担当 | cdf46aa | `cursor-real-device-verification-plan.md` の PERF-DEVICE-04・DIST-DEVICE-01〜04 ほか全項目、署名証明書の用意 |
| 10 GPT 3巡レビュー是正・ASR 速度 | REV-001〜008 実装・文書化、一括処理のエンジン使い回し・EcoQoS 解除 | d220279 | REV-009〜011（CI・実機）、PERF-DEVICE-05 |

### ステージ 10 のメモ

- GPT 3巡レビュー（`gpt-three-pass-product-review-2026-12-18.md`）の是正記録は同文書の末尾。
- ASR の速度: 構成（スレッド数・Partial）はすでにライブラリの上限（RTF 約 0.037）に近く、変えても差は出ない。効くのはエンジン作成（約 1.9 秒）を一括処理で繰り返さないことと、Windows の電力抑制を外すこと（`asr-performance-plan.md` §12.7）。

### ステージ 9 のメモ

- 計測（W2-7）: `app-core` の例 `edit_bench` で編集操作の応答を測った（`docs/performance.md`）。1 万発話（約 13 時間分）で 1 回 10〜20 ms、10 万発話で約 0.2 秒。時間の 8 割は操作ごとに画面向けの射影を作り直して差分を取る処理。想定する長さでは問題にならないので変えない（必要になったら変わった発話だけ射影し直す）。PERF-004（PCM の写し）は認識の CPU 時間の 0.1% 未満で変えない。PERF-005（`to_mono`）は製品のコードから呼ばれていない。
- 署名（W3-5）: リリース CI はシークレット `WINDOWS_CERT_PFX`（PFX の base64）と `WINDOWS_CERT_PASSWORD` があれば証明書を取り込み、`certificateThumbprint`・SHA-256・タイムスタンプで署名する。無ければ未署名で作る。どちらでも `SHA256SUMS.txt` を成果物とリリースに付ける。未署名のときの案内は `distribution.md`。
- 更新・アンインストール（W3-6, AT-025）: 更新はインストーラの上書き（ポータブル版は `data` を移す）。インストーラの更新モードはデータを消さない。アンインストールの「データも削除する」は既定で外れていて、文言を「設定・辞書・話者の一覧・未保存の録音も削除する（.vdoc と声紋は残る）」に変えた（`src-tauri/nsis/*.nsh`、`customLanguageFiles`）。

### ステージ 8 のメモ

- リリース CI（`.github/workflows/release.yml`）: タグ `v*` で下書きのリリース、手動実行で成果物だけ。ASR は非公開の sherpa-embed-asr を `tools/package/asr-source.env` のコミットに固定して Windows ランナーで作る（`pack_distro.ps1 -Flavor lib` → `stage-asr.ps1` → `asr_bundle_check` で版と同梱物を確認）。**リポジトリのシークレット `ASR_REPO_TOKEN`（sherpa-embed-asr を読めるトークン）が無いと最初の手順で止まる。**
- 版: `tools/check-version.sh` が 3 か所の一致を CI で、タグとの一致をリリースで確かめる。版を上げるときは 3 か所を同時に。
- ライセンス: `tools/package/third-party-notices.mjs` が Rust（Windows・Linux の実行時依存）と npm（本番依存）の表記を `src-tauri/licenses/third-party-notices.txt` に生成。依存を変えたら再生成（CI は `--check`）。ASR 側は配布物の `licenses`。どちらもインストーラ・ZIP に入り、設定の「このアプリについて」から読める。
- 決定（2026-12-18）: WebView2 は同梱しない（通常版のみ）。無い PC ではインストール時に通信が要る。
