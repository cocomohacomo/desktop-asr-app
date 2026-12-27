# 機能・UX Deepレビュー実装計画

- 基準仕様: docs/basic-specification.md v3.14
- 基準UI契約: docs/ui-state-contract.md
- 基準コミット: 05f2237400d100408bfeb5b9a296de9cc72d78b4
- 方針: P0のデータ整合性を先に修正し、その後に編集UX、音声/ASR、ライブラリ、エラーUXを実装する。
- 完了の定義: コード実装、回帰テスト、Windows/Linux CI、該当する実機受入を別々に記録する。CI成功だけで実機受入済みとはしない。

## 1. 実装トラッカー

| ID | 領域 | 要求 | 優先度 | 変更候補 | 受入条件 |
|---|---|---|---|---|---|
| UX-01 | 編集基盤 | DOM UTF-16位置とUnicode書記素位置の変換を一元化 | P0 | textOffsets.ts, Transcript.tsx | 結合濁点・絵文字ZWJ等で編集/分割/提案位置が一致 |
| UX-02 | 声紋 | 登録対象区間選択・試聴・明示確認 | P0 | Transcript.tsx, LibrariesScreen.tsx, voiceprint command | 固定先頭3秒登録を廃止。選択音声のみ対象、確認後に登録 |
| UX-03 | 話者 | 複数speaker spanを表示・編集 | P1 | Transcript.tsx, speaker commands/domain | 全speaker spanの境界とラベルを表示。割当・Undoで整合 |
| UX-04 | 編集UX | Segmentを跨ぐ連続本文編集 | P1 | Transcript/editor state/contract | カーソル・範囲選択・IME・Undoが文書全体で一貫 |
| UX-05 | 話者管理 | 新規話者、改名、統合、未割当、一括割当 | P1 | contract, app-core, mock, LibrariesScreen, Transcript | キーボードだけで完結し参照/話者spanを壊さない |
| UX-06 | 音声入力 | 入力デバイス・チャンネル選択と診断 | P1 | contract, audio, app-core, settings UI | 対応チャンネル・デバイス状態を実機で確認して設定 |
| UX-07 | ASR | auto/mix/separateと主言語設定 | P1 | contract, settings, engine adapter, AsrSettingsPane | 設定スナップショットがLive/Offline双方へ意図どおり反映 |
| UX-08 | 取り込み | 形式/デコード事前検査と保存先選択の2段階フロー | P1 | audio import commands, AppShell, import UI | 非対応/破損/OS依存形式の判定を表示し、原本を変更しない |
| UX-09 | 波形 | 録音時間アンカー、ズーム、チャンネル別表示 | P1 | Waveform, contract, app-core waveform | 録音/再生追従を分離。ポインター位置基準ズーム、1ch制約 |
| UX-10 | 再生 | 0.5〜5.0倍0.1刻み、音量5%刻み | P1 | PlaybackControls | UI選択肢と契約許容範囲を一致 |
| UX-11 | キーボード | 変更、検索、カテゴリ、競合検知、初期化 | P1 | keyboardShortcuts, settings contract/UI | OS標準優先、編集欄で文字入力を妨げない |
| UX-12 | 辞書 | カテゴリ・用語編集/削除・検索 | P1 | contract, app-core DB, LibrariesScreen | 単語単位のCRUD、カテゴリ別検索・選択 |
| UX-13 | エラー | 状態/影響/保全/次の操作を共通表示 | P1 | Notice contract, StatusBar, NoticeStack, dialogs | エラー種類ごとにデータ保全境界と次操作を説明 |
| UX-14 | エンジン状態 | Live/Offline/メモリ制限の詳細表示 | P1 | StatusBar, AsrSettingsPane | 制限機能と解除条件がユーザーに分かる |
| UX-15 | 文字送り | 20文字/秒とユーザー設定 | P2 | partial display queue, settings | Partial/Final確定と独立、過負荷で演出だけ縮退 |
| UX-16 | 用語 | 内部英語状態・エラーの日本語ラベル統一 | P2 | LibrariesScreen, noticeLabels, feature labels | UIに内部enum名や生の状態名を露出しない |
| UX-17 | 設定情報設計 | アプリ/プロジェクト/ライブラリ設定の整理 | P2 | LibrariesScreen, ProjectCare, WorkspaceShell | 設定スコープを明示し、同じ設定の入口を重複させない |

## 2. 変更時の必須不変条件

1. 音声原本・録音ジャーナルはUI改修や認識失敗によって破棄/上書きしない。
2. 音声位置の正本は整数Sample Position。秒・ピクセル・文字数から推測しない。
3. 編集位置はUnicode書記素境界。DOM UTF-16オフセットとコア書記素オフセットを混在させない。
4. Segment本文、speaker span、時間情報、Chunk関連付けは一つの意味的更新として確定する。
5. Partial描画・文字送りはFinal確定、保存、録音、入力応答を遅延させない。
6. 声紋はユーザーの明示選択・確認後だけ登録し、暗号化ストアの既存方針を維持する。
7. 新規Command/EventはRust契約、TypeScript生成物、Mock、実装、テストを同じPRで同期する。
8. 実機依存の機能は未検証/モデル依存/利用不可を明示し、動作するかのように見せない。

## 3. CI投入前レビューゲート

- 仕様節とCommand/Event/Domain/UIの対応を確認する。
- 成功経路だけでなく拒否・取消・保存失敗・古いrevision・読み取り専用・音声なしを確認する。
- RUSTFLAGS=-D warnings を前提にRustのfmt/clippyを静的レビューする。
- TypeScript strict/noUnused/型生成の整合を確認する。
- テストの一時ファイル・共有状態・並列実行競合を確認する。
- UI操作テストはMock専用挙動を本番機能と混同していないか確認する。
- PR CI失敗時はログを取り、根本原因を修正して再投入する。単純な再実行で隠さない。

## 4. 2026-12-11 main 実装状態（再監査）

- 監査基準 main: `6d69046109420e657437ee74c8d9c1fc896309f0`
- PR #30: 話者spanのキャレット位置割当を実装・マージ済み。
- PR #31: キャレット位置の書記素境界変換を純粋関数化し、結合文字・ZWJ絵文字・範囲選択の回帰テストを追加。マージ済み。
- PR #31 CI: Frontend / Windows Rust / Linux Rust 全成功。
- main push CI run #48704140879: Frontend / Windows Rust / Linux Rust 全成功。
- ローカル環境でのcheckout/build/testは実行していない。実行結果の根拠はGitHub Actions。
- 実機受入は未実施。CI成功を実機受入済みとは扱わない。

| ID | 2026-12-11の状態 | 現行mainで確認した実装・残り |
|---|---|---|
| UX-01 | 実装済み | DOM UTF-16と書記素オフセット変換、境界検査、回帰テスト。PR #31で範囲選択・結合文字・ZWJ絵文字の境界を追加検証。 |
| UX-02 | 部分実装 | Segment選択、試聴、明示確認後の声紋登録導線あり。登録の前にコアが音声の品質（無音を除いた声の長さ・声と雑音の差・音割れ）を測り、足りなければ登録せず理由を知らせる。登録できない発話はボタンのツールチップに理由、確認画面に条件を出す（C6）。残り: 暗号化ストアでの実機登録と、品質の閾値の実音声での調整。 |
| UX-03 | 部分実装 | 複数speaker spanの本文表示とspan-at-caret割当あり。話者の作成・改名・統合などのCRUDは未実装。 |
| UX-04 | 部分実装 | 確定は編集開始時点の本文との最小差分TextOp（全文置換を廃止）、編集開始revisionを基点に送り編集中のFinalをコアで合成。表示中の本文でSegmentをまたぐ選択の削除・文字入力・貼り付け・切り取りを1つのTextOp（1 Undo単位、隣は自動結合しない）で確定。未確定変更が無いとき矢印キーで隣のSegmentへキャレットを連続移動。編集欄の端で Shift+矢印を押すと編集をやめて隣の Segment へ続く選択にし、表示中の本文では Shift+矢印で選択を Segment をまたいで伸ばす。Segment をまたぐ選択中の IME 入力は隠し欄で受け、確定した文字で選択を 1 つの TextOp（1 Undo 単位）で置き換える（B1）。残り: 文書全体を 1 つの contenteditable にする作り替えは行わない（Segment 単位の編集欄を保つ）。実 IME（WebView2・WebKit）での確認は実機（E）。 |
| UX-05 | 部分実装 | CreateSpeaker / RenameSpeaker / MergeSpeakers をRust契約・TS生成・Mock・コア・UIで追加。話者一覧の変更を本文の変更と同じUndo単位（`UndoEntry.extra`）に入れ、統合は話者spanの付け替えと一覧からの削除を1操作で確定（ASRの話者ラベルの対応も付け替え、Undoで戻す）。声紋ストアは変更しない。名前の空・重複・64文字超は拒否。UIは「話者を管理」ダイアログ（キーボードだけで作成・改名・統合、参照数と未割当数を表示）。`DeleteSpeaker`（参照を未割当に戻し一覧から外す、1 Undo 単位）と `SetSpeakerRole`（役割ラベル、.vdoc の speakers に任意項目 `role`）を追加し、話者の管理で削除・役割の入力・本文で選んだ発話への一括割当（`AssignSpeaker` の Segments、1 Undo 単位）ができる（B2）。 |
| UX-06 | 部分実装 | `RequestInputDevices` / `SetInputDevice` / `InputDevicesChanged` を追加。OS の入力デバイス一覧（既定・チャンネル数・サンプルレート）を表示し、選んだ ID をアプリ共通設定（アプリ管理DB）に保存して次の録音から使う。選んだデバイスが外れたら一覧で示し、録音の開始は失敗させる（既定へ黙って切り替えない）。設定画面に「音声入力デバイス」。`SetInputChannels` で使うチャンネルを選び（録音ファイルにも選んだチャンネルだけが残る）、`SetInputLevelTest` で録音せずに選んだデバイス・チャンネルのレベルを確かめられる。録音中もコアが `InputLevel`（dBFS）を送る（A4）。残り: 録音中の抜き差しとレベルの実機受入。 |
| UX-07 | 部分実装 | `SetRecognitionOptions { mode, primaryLanguage }` を追加し、`AsrSettingsView` に認識モード・注記・主言語・選べる言語を加えた。アプリ共通設定として保存し、エンジン設定（`EngineConfig.mode`・`language`）に入れてライブ・ファイル認識の双方で同じ値からエンジンを作る（変われば録音・認識の後に作り直す）。ライブラリへは `input_mode`・`language` として渡す。主モデルは日本語だけなので、英語は理由つきで主言語に選べない。認識設定ペインに選択欄。認識モードが mix 以外（auto・separate）なら、録音・取り込み・再認識・バッチの多チャンネル音声をチャンネルを混ぜずに 16 kHz へ変換し、`asr_engine_push_pcm_interleaved` で渡す（A2）。mix と 1 チャンネルの音声は今まで通り mono。認識（ファイル・録音）の確定の後に統計の `input_mode_used` を読み、`AsrSettingsView.inputModeUsed` で送って認識設定ペインに「直近の認識で使われた扱い」を出す（A3）。`SetProjectRecognitionMode` で認識モードをプロジェクトごとに上書きでき（.vdoc の `asrSettings.recognitionMode`）、ライブ・ファイル認識のエンジン設定は上書き → アプリ共通の順で決める（A5）。残り: separate のチャンネル別 Final の実機確認。 |
| UX-08 | 部分実装 | `InspectAudio` → `AudioInspected`（形式・長さ・サンプルレート・チャンネル・サイズ、先頭と末尾の試しデコード、判定 supported / environmentDependent / unsupported / broken / unreadable）。原本は読むだけ。APP-09の2段の画面（1. 音声を検査、2. 出力先を確認）を追加し、デコードを確認できたときだけ取り込める。保存先を選んだ場合は取り込み後に SaveAs。取り込み画面へのドロップで検査を始め、入力欄で選んだ保存先が既にあるときは上書きの前に確認する（C4）。残り: 実機のドロップ・各形式（M4A/AAC 等）の受入。 |
| UX-09 | 部分実装 | 波形ズーム、ポインター位置アンカー、マルチチャンネル表示、録音/永続化境界表示あり。拡大率とチャンネル別表示はこの PC に保存し、開き直しても残る（B3）。残り: 統合受入。 |
| UX-10 | 実装済み | 再生速度0.5〜5.0倍0.1刻み、音量5%刻みのUIとコマンドあり。実機の出力品質試験は別途。 |
| UX-11 | 部分実装 | `SetKeyBindings` / `KeyBindingsChanged` を追加し、既定から変えた操作の割り当てだけをアプリ共通設定（アプリ管理DB）へ保存（購読開始時にも届く）。コアと Mock は同じ操作の重複・同じキーの二重割当を拒否。UI の「キーボードショートカット」を一覧から変更画面にし、検索・カテゴリ・「変更」で次のキーを割り当て（Esc で取消）・競合と OS 標準（Ctrl+C/V/X/A 等）と修飾なし文字の拒否・操作ごと/すべて既定に戻す。Enter・Esc・Tab・Shift+矢印など文脈で決まる操作は固定として表示。グローバル操作の判定は保存した割り当てを使い、エディタのツールチップも割り当てに追従。編集画面が保存した割り当てを `ShortcutBindingsContext` で配り、保存・左右ペイン・波形のツールチップは操作名から今のキーを引く。ショートカット設定は各キーを外せ、「追加」で 1 操作に 4 つまでキーを足せる（C3）。残り: OS ごとの予約キーの実機確認。 |
| UX-12 | 部分実装 | `UpdateDictionaryTerm`（`original` の語を置き換え、無ければ追加）/ `DeleteDictionaryTerm` を追加し、変えた後の語を `DictionaryTerms` で返す。辞書の規則（重複・空・64 文字）に合わなければ `InvalidSetting`、無い語は `UnknownItem` で何も変えない。用語に `category` を加え、アプリ管理 DB を版 2 へ移行（`ALTER TABLE ... ADD COLUMN category`、移行前のバックアップを残す）。設定の書き出し・取り込みにもカテゴリを含める（エンジンへは渡さない）。辞書ライブラリに用語の一覧（用語・読み・別名・カテゴリの検索、カテゴリ/未分類で絞り込み、1 語ずつ追加・編集・確認つき削除、拒否の理由表示）。語を選んでカテゴリをまとめて変える・カテゴリを改名する（`SetDictionaryTerms` で一覧ごと置き換え）、200 語を超えたら見えている行だけを描く（C5）。残り: 実機での 2 万語の操作感の受入。 |
| UX-13 | 部分実装 | `app/noticeGuide.ts` に知らせコード・拒否コードごとの「影響・データの状態・次の操作」の対応表を置き、NoticeStack（エラー・警告）と StatusBar（コマンドの拒否。影響とデータはツールチップ）で共通表示。データの状態はコアのメッセージで確かめられるものだけを書き、未知のエラーは断言しない汎用の説明にする。主要な知らせ・拒否は次の操作をボタン（別名で保存・認識設定を開く・設定を開く）で持ち、通知とステータスバーから 1 クリックで進める（C1）。影響・保全区分は UI 側の対応表のまま持つと決めた（D1）。残り: 各ダイアログ内のエラー文への説明の適用。 |
| UX-14 | 部分実装 | 認識設定ペインに「エンジンの状態」（`app/engineDetails.ts`）。リアルタイム認識（準備中・使える・使えない・設定の反映失敗で前の設定のまま）と再認識・ファイル認識（未読み込み・読み込み中・待機・処理中）を説明つきで出し、制限中の機能（メモリ不足・機能の状態・英語モデル・声紋ストア）を理由と解除条件つきで重複なく並べる。制限があれば開いた状態で表示。StatusBar のメモリ制限にも解除条件。コアは接続時に機能の状態（`FeatureStates`、エンジンの作り手が知る範囲）を受け取り購読開始時にも送る。録音・認識の無いときに空きメモリを測り（Tauri は sysinfo）、仮のしきい値（2048 MB 未満で英語モデル、1024 MB 未満で話者識別も）で次のエンジンの作り直しから止め、`limitedByMemory` で知らせる（A1）。残り: しきい値の実機計測、Offline/バッチの録音中制限。 |
| UX-15 | 部分実装 | Partial の本文を既定 20 文字/秒で書記素ごとに書き足す（`app/typewriter.ts`・`useTypewriter`）。認識の書き換えは共通の先頭を残して違う部分を消し、1.5 秒分より遅れたら演出を縮めて追いつく（内容は落とさない）。Final の確定・Partial の消去は演出を待たずにすぐ反映。認識設定ペインの「表示」で 送らない/10/20/40 文字/秒 を選べ、この PC の表示の好みとして保存（localStorage）。読み上げ用に全文を aria-label に持つ。残り: 低速 PC での描画負荷の実測、アプリ管理 DB への保存へ寄せるか（UX-17 の設定整理と合わせて判断）。 |
| UX-16 | 部分実装 | 全コンポーネントの静的監査（`app/labelAudit.test.ts`）: JSX の本文に enum の値（kind / state / stage / verdict / level / mode）や ISO 時刻をそのまま差し込んでいないかを試験で検出。見つかった声紋バックアップの種類（device / passphrase）を「この PC 用 / パスフレーズ用」に、辞書・声紋・版・バックアップ・復旧の生の ISO 時刻を端末時刻の表示に直した。未知の知らせコードは汎用の見出し、未知のエラーは断言しない説明（UX-13）。画面に出る文言（Rust のメッセージ・Undo の名前・UI）の Segment / Chunk を「発話」「チャンク」にそろえた（D3）。残り: 実機で表示される文言の通し確認。 |
| UX-17 | 部分実装 | 設定の置き場所の一覧（`app/settingsMap.ts`）を 1 か所に定義し、設定画面の先頭に「設定の置き場所」（設定・範囲 この PC / アプリ共通 / プロジェクト・変える場所・保存先）を表示。設定ごとに入口は 1 つ（試験で重複を検出、プロジェクト範囲は .vdoc に保存することも確認）。ホームのバックアップ欄の見出しを日本語にし、アプリ共通の自動保存・バックアップ間隔に範囲を明示。一覧の各行に「開く」を付け、認識設定ペイン・辞書／話者ライブラリ・ホーム・設定画面の節へ移れる。認識設定ペインは「アプリ共通（すべてのプロジェクト）」「このプロジェクト」「詳細設定（アプリ共通）」に分けた（C2）。残り: 文字送りの保存先をアプリ管理 DB に寄せるかの判断（D2）。 |

## 5. 統合実装の必須順序と停止条件

1. UX-04: 連続本文編集UIを実装する。Segment横断の最小差分TextOp、書記素境界、選択/キャレット、IME、キーボード、編集中に到着するFinal、stale revision、ロック、Undoを統合して検証する。全文置換でSegment/時間/話者属性を破壊する実装は禁止。
2. UX-05: speaker管理コマンドと永続化・Undoモデルを先に定義する。話者エントリがTranscriptDocumentのUndo履歴とは別管理である点を解消し、Create/Rename/Mergeの原子性、参照更新、他プロジェクト共有voiceprintへの非破壊性をテストする。
3. UX-06〜08: 入力デバイス列挙/選択、ASR mode/languageのエンジン設定伝搬、Import preflight/保存先フローをRust契約・TS生成・Mock・本番実装・テスト一式で追加する。
4. UX-11/12: 設定永続化を伴うショートカットカスタマイズ、辞書用語CRUD/検索/カテゴリを追加する。
5. UX-13〜17: エラー回復案内、状態詳細、Partial表示速度、表記統一、設定情報設計を統合する。
6. 全PRでCI前の静的差分レビューを必須とする。CI失敗時は対象job logを確認して原因を修正し、再CIが全成功してからmainへマージする。
7. 最後にmain HEADの全差分を再レビューし、Linux/Windows/Frontend CI全成功を確認する。実機受入は別ゲートとして記録する。

### 実機受入が必要な未確認事項

- Windows実機のモデル読込、実マイク録音、Live ASRおよびOffline再認識。
- 入力デバイスの抜き差し、チャンネル配置、デバイス切替後の録音。
- 日本語/空白を含むパス、WebView2、インストーラ/アンインストーラ。
- 長時間録音・再生、Final遅延、RSS、UI応答性。
- ディスク満杯/アクセス拒否とStop競合、プロセス強制終了後の録音ジャーナル復旧。
- 終了時の持続I/O障害におけるmarker/lock lifecycle。
- 実環境での暗号化声紋ストア登録・読込・バックアップ・復元。

**監査結論:** mainはCI greenだが、UX-04/05/06/07/08などのP1機能が未完成のため、全UX実装完了・実機受入完了・リリース可能とは判定しない。

## 6. 実装記録

次の工程の一覧は `docs/ux-next-steps.md`。

### UX-04 第1段（2026-12-11）

- `apps/desktop/src/app/textDiff.ts`: 書記素単位の共通先頭・末尾を除いた最小のinsert/delete/replace。結合文字・ZWJ絵文字・繰り返し文字のテスト。
- `apps/desktop/src/app/documentSelection.ts`: DOM選択（UTF-16）→書記素のTextSpan、文書順への正規化、話者名など本文外の文字の除外、横断範囲の本文抽出。
- `Transcript.tsx`: 確定を最小差分に変更、編集開始revisionを保持、横断選択の削除・入力・貼り付け・切り取り、矢印キーでの隣Segmentへの移動、IME変換中のキーを処理しない。
- Mock: Segment横断の1操作の削除・置換、書記素をIntl.Segmenterでそろえた。複数操作の横断は拒否（コアと同じくPendingEdit）。
- コアの回帰テスト: 横断置換が1差分・1 Undo単位で隣を結合しないこと、範囲外へ広がる複数操作の拒否。
- 未対応: Segmentをまたぐ選択中のIME入力（表示中の本文は編集面ではないため、IMEは編集モードで行う）、Shift+矢印での横断選択。Mockは古いrevisionを一律拒否し、単一Segment編集で話者spanを1つにまとめる（コアは合成・保持する）。

### UX-05 第1段（2026-12-11）

- 契約: `CreateSpeaker { name }`、`RenameSpeaker { speakerId, name }`、`MergeSpeakers { baseDocRevision, sourceId, targetId }`。読み取り専用では拒否。
- `editing::UndoHistory<X>`: Undo単位に文書外の変更（`extra`）を載せられるようにした（既定は `()`）。
- コア `speakers.rs`: `SpeakerOp`（作成・改名・統合）を前向き・逆向きに当てる。Undo/Redoは文書の変更と話者一覧の変更を同時に戻す・進める。統合は `domain::structure::replace_speaker` で本文の話者を付け替え、ロック中の範囲に触れるなら拒否。
- 回帰テスト: `crates/app-core/tests/speakers.rs`（作成・改名のUndo/Redo、統合の原子性と本文不変、拒否時の無変更）、Mock・UIの集計テスト。
- 永続化は既存の .vdoc 保存（話者一覧はスナップショットに含まれる）とリカバリジャーナルを使う。

### UX-08 第1段（2026-12-11）

- `audio::probe_file`: 形式判別と先頭・末尾の試しデコード。開けない・判別できない・途中で切れている・空を分けて返す。回帰テストは正常WAV・無いファイル・非音声・空・途中で切れたWAV・原本不変。
- コア `import_check.rs`: 判定と表示用の項目を作る。M4A/AAC/MP4/WMA はデコードできても「環境依存」。アクターの `InspectAudio` は文書・プロジェクトに触れず、結果をイベントで返す。
- UI: ワークスペースの「音声を取り込む」から APP-09 の画面へ。検査中・判定・理由を表示し、取り込めない判定ではボタンを無効にする。Mock は拡張子と名前（missing / broken）で判定を作る。

### UX-06 第1段（2026-12-11）

- `audio::InputDevice` をデバイス機能の外へ出し、既定形式（チャンネル・サンプルレート）を足した。
- `Microphone` トレイトに `open_device`・`devices` を足した（既定の実装は従来どおり既定デバイスだけ）。Tauri の実装は cpal で列挙・指定して開く。
- コア `input_device.rs`: 選択の検証（今の一覧に無い ID・列挙の失敗は拒否、既定へ戻すのは常に可）、保存、一覧の表示（選んだものが無い印）。
- UI: 設定画面の「音声入力デバイス」。Mock は 2 台の仮デバイス。

### UX-07 第1段（2026-12-11）

- 契約 0.23.0: `RecognitionMode`（auto / mix / separate。array は出さない）、`LanguageOption`、`SetRecognitionOptions`。
- コア: `Core::wanted_engine_config` でライブ・バッチが同じ設定のスナップショットを使う。使えない主言語は `FeatureUnavailable` で拒否（何も変えない）。保存した値が使えなくなっていれば日本語に戻して読む。
- Tauri: `input_mode`・`language` をエンジンのオプションへ。
- 試験: コアの作り直し・拒否（`tests/settings.rs`）、Mock（`MockBackend.settings.test.ts`）。

### UX-11 第1段（2026-12-11）

- 契約 0.24.0: `KeyBinding { action, keys }`、`SetKeyBindings`、`KeyBindingsChanged`。操作の一覧と既定のキーは UI（`keyboardShortcuts.ts`）が持ち、コアは変更だけを保存する（`ui.keyBindings`）。
- コア `key_bindings.rs`: 形の確認（256 個まで、1 操作 4 キーまで）と保存。競合は、効く場所を知っている UI が確かめる。読み込んだ値が規則に合わなければ使わない。
- UI: `ShortcutSettings`。`comboFromEvent`（⌘ は Ctrl 扱い）、`bindingProblem`（OS 標準・文字入力・競合）、`overridesFrom`（既定との差分）。
- 試験: コアの単体試験、`keyboardShortcuts.test.ts`、Mock のスナップショット。

### UX-12 第1段（2026-12-11）

- 契約 0.25.0: `DictionaryTerm.category`、`UpdateDictionaryTerm`、`DeleteDictionaryTerm`。
- store: 版 2（`dictionary_terms.category`）。版 1 の DB を開くと移行前のバックアップを作って移行する（`版1のdbを移行して用語を残す`）。カテゴリも用語と同じ文字の規則で確かめる。
- コア: 1 語の操作は辞書全体を読み、変えて、規則を確かめてから書き戻す（失敗すれば変えない）。
- UI: `DictionaryTermList`（`app/dictionaryTerms.ts` の絞り込み・編集欄の変換）。Mock も同じ規則で拒否する。

### UX-13 第1段（2026-12-11）

- UI のみ（契約は変えない）。`noticeGuide(code, level)`・`rejectGuide(code)`。情報と対応表に無い警告には説明を付けない。
- 試験: `noticeGuide.test.ts`（既知・未知・情報・拒否コード）。

### UX-14 第1段（2026-12-11）

- UI のみ。`engineDetails(status, settings, features, voiceprints)` と `EngineDetails`。試験 `engineDetails.test.ts`。
- 気づいた点: 実アプリのコアは `StatusView.limitedByMemory` を常に空で、`FeatureStates` を送っていない。画面は今ある状態（エンジンの状態・反映の失敗・英語モデル・声紋ストア）から組み立てる。

### UX-15 第1段（2026-12-11）

- UI のみ。`typewriterStep(shown, target, elapsedMs, rate)` は純関数で、`useTypewriter` が requestAnimationFrame で進める。試験 `typewriter.test.ts`（速さ・書き換え・追いつき・なし・保存値）。

### UX-16 第1段（2026-12-11）

- `labelAudit.test.ts` は `import.meta.glob` で components/*.tsx を読み、属性以外の行の生の値を探す（規則自体の試験つき）。
- エンジン状態の表示モデルの項目名は監査に掛からないよう `stateLabel` にした（中身は日本語）。

### UX-17 第1段（2026-12-11）

- UI のみ。`SETTINGS_MAP` と `SettingsMap`。試験 `settingsMap.test.ts`（入口の重複・範囲と保存先の対応）。

### A1（2026-12-11）: 機能の状態とメモリによる制限をコアから送る

- `EngineFactory::features`・`available_memory_mb`（既定は空・測らない）。`app-core::resources`（`limited_by_memory` の判定、`set_features`・`set_available_memory`）。
- `wanted_engine` はメモリで止めた機能を外す（録音・認識中は測り直さない）。
- 試験: `resources` の単体試験、`tests/settings.rs` の `メモリが足りなければ重い機能を止めて知らせ_機能の状態を送る`。

### A2（2026-12-11）: 多チャンネルの供給

- audio: `ChannelResampler`（チャンネルごとに 16 kHz へ、出力はインターリーブ）と、mono と切り替える `Converter`。`RecorderConfig.keep_channels` で録音の ASR 向け出力も多チャンネルにできる。
- asr-adapter: `Engine::push_interleaved`、`LiveEngine::feed_interleaved`・`try_feed_interleaved`。エンジンスレッドはチャンネル数ごとにためて、フレームの境目で切って渡す。`keeps_channels()` はオプション `input_mode` が mix 以外のとき真。
- app-core: `Recognizer::feed_channels`・`feed_live_channels`（既定は平均して mono）と `keeps_channels`。ファイル認識・再認識・バッチは `FileFeeder`、録音は `on_pcm` で使い分ける。
- separate の注記は「チャンネルごとに 1 人の話者として認識。1 チャンネルは mix と同じ」に変えた。Tauri の `arrayMode` は「モデル次第」。
- 試験: `ChannelResampler` が各チャンネルを mono 変換と同じに保つこと、`FileFeeder` が認識器とチャンネル数で供給を選ぶこと。チャンネル別 Final の確認は実機（E）。

### A3（2026-12-11）: ライブラリが選んだ入力の扱いの表示

- 契約 0.26.0: `AsrSettingsView.inputModeUsed`（`mix` / `separate` / `array`、未認識なら null）。
- app-core: `Recognizer::input_mode_used`（LiveEngine は確定の後に統計 JSON を読む）。認識・録音の確定の後にアクターへ送り、変わったときだけ認識設定を送り直す。
- UI: 認識モードの下に「直近の認識で使われた扱い: …」（`app/inputModeUsed.ts`）。
- 試験: コアの単体試験（値の反映・同じ値や空の報告は送らない）と表示名の試験。

### B1（2026-12-11）: Segment をまたぐ選択と IME 入力

- 編集欄: 未確定の変更が無く、キャレットが端にあるとき Shift+矢印で編集を終え、今のキャレットから隣の Segment の端までを表示中の本文の選択にする（`useLayoutEffect` で描画後に置く）。
- 表示中の本文: Shift+矢印は `Selection.modify("extend", …)` で Segment をまたいで伸ばす（`extendStep`）。
- IME: 横断選択中に変換が始まる（`Process` / 229）と隠し欄へ移し、確定（`compositionend`）した文字で選択範囲を 1 つの TextOp で置き換える。取り消しは 1 回で戻る。
- 確認: Mock で編集欄の末尾から Shift+→ 3 回で次の Segment の先頭 2 文字まで選び、変換の確定で 1 操作に置き換わり、Ctrl+Z 1 回で戻ることを確かめた。判定関数に単体試験。

### B2（2026-12-11）: 話者の削除・役割・一覧からの一括割当

- 契約 0.27.0: `SpeakerView.role`、`DeleteSpeaker { baseDocRevision, speakerId }`、`SetSpeakerRole { speakerId, role }`。
- .vdoc: `speakers.json` の各話者に任意の `role`（無ければ書かない。古いファイルはそのまま読める）。
- app-core: `SpeakerOp::Deleted`（参照を未割当へ、ASR の話者ラベルの対応も外し Undo で戻す）、`SpeakerOp::RoleChanged`。読み取り専用では拒否。
- UI: 話者の管理の各行に役割の入力（Enter・フォーカスを外すと確定、Esc で戻す）、削除（確認ダイアログ）、本文で選んだ発話があれば「選択中の N 件に割り当て」。
- 試験: コア（削除と Undo、役割の付け外しと Undo）、Mock（削除・役割と Undo）。Mock で一括割当と行の表示を確かめた。

### C1（2026-12-11）: 知らせの次の操作をボタンに

- D1 の判断: 影響・保全区分は契約に持たせず、UI 側の対応表（`app/noticeGuide.ts`）で持つ。文言は画面の都合で変わり、コアの判断に要らないため。コードの網羅は試験（拒否コードは型で、Notice は IPC の実データ）で守る。
- `NoticeGuide.action`（`saveAs` / `openAsrSettings` / `openSettings`）とボタン名。保存の失敗・衝突・読み取り専用・保存先が必要 → 別名で保存、認識の失敗・使えない・設定を反映できない・メモリ制限・機能が使えない → 認識設定を開く、録音デバイスが外れた・設定を保存できない・戻せない → 設定を開く。
- NoticeStack は押すと知らせを閉じて実行する。ステータスバーの拒否表示にも同じボタン。認識設定を開くは編集画面へ戻って右のペインを開く。
- 試験: 対応表とボタンの表示。Mock の保存失敗で通知に「別名で保存」が出ることを確かめた。

### C2（2026-12-11）: 認識設定ペインの節分けと設定の置き場所からの移動

- 認識設定ペイン: 認識モード・主言語を「アプリ共通（すべてのプロジェクト）」、英語モデル・話者識別・正文化の上書き・追加辞書・既知話者を「このプロジェクト」、ホットワードなどを「詳細設定（アプリ共通）」に分けた。
- `SETTINGS_MAP` の各行に開く先（`SettingTarget`）を持たせ、設定画面の一覧に「開く」ボタン。認識設定ペイン（編集画面へ戻り右のペインを開く）、辞書・話者ライブラリ、ホーム、同じ画面の節（音声入力デバイス・設定の書き出し）へ移る。プロジェクトが無いときの編集画面行は理由つきで押せない。
- 試験: 一覧の開く先と見出しの対応。Mock で辞書ライブラリと認識設定ペインへ移れることを確かめた。

### A4（2026-12-11）: 入力チャンネルの選択と入力レベルの確認

- 契約 0.28.0: `SetInputChannels { channels }`（0 始まり、`null` はすべて）、`SetInputLevelTest { active }`、`InputDevicesView.selectedChannels`・`levelTest`。
- audio: `PickChannels`（選んだチャンネルだけを取り出す音源）、`Metered`（読んだ音声のチャンネル別ピークを間隔ごとに dBFS で知らせる）。
- app-core: 選んだチャンネルはアプリ共通の設定（`audio.inputChannels`）に保存し、デバイスのチャンネル数を超える番号は拒否、デバイスを変えたらすべてに戻す。録音とレベルの確認は同じ `open_input`（デバイス → チャンネル選択 → 計測）で音源を開き、`InputLevel` を 50 ms ごとに送る（これまでコアは送っていなかった）。確認は録音の開始・デバイスやチャンネルの変更・終了で止め、録音中は始めない。
- UI: 設定 › 音声入力デバイスに「使うチャンネル」（全部選ぶと「すべて」、最後の 1 つは外せない）と「入力レベルを確認」・チャンネル別メーター。メーターは dBFS を -60〜0 dB で表示する（状態バーも同じ換算）。
- 試験: 音源部品の単体試験、コアの単体試験（範囲外の拒否・デバイス変更で解除）、アクターの試験（選んだ 1 チャンネルのレベルが届き、録音の開始で確認が止まり、録音も 1 チャンネル）、UI の換算・切り替えの試験。Mock で表示を確かめた。

### A5（2026-12-11）: 認識モードのプロジェクト上書き

- 契約 0.29.0: `SetProjectRecognitionMode { mode }`（`null` でアプリ共通に戻す）、`AsrSettingsView.projectRecognitionMode`・`effectiveRecognitionMode`。
- .vdoc: `project.json` の `asrSettings.recognitionMode`（`auto` / `mix` / `separate`。無ければ書かない。知らない値は読むときに無視）。
- app-core: `effective_recognition_mode()` をエンジン設定（`EngineConfig.mode`）と注記に使う。上書きはプロジェクトの変更（未保存の印、読み取り専用では拒否）で、次のエンジンから効く。
- UI: 認識設定ペインの「このプロジェクト」に認識モードの選択（「アプリ共通に従う（…）」）。設定の置き場所の一覧に行を足した。
- 試験: .vdoc の保存と読み戻し、コア（エンジン設定・表示・戻す）、Mock。

### C3（2026-12-11）: ツールチップの追従と複数キー

- `app/shortcutHints.tsx`: `ShortcutBindingsContext`（編集画面が `resolveBindings(session.keyBindings)` を渡す）と `useShortcutHint(文言, 操作)`。保存（AppHeader）・左ペイン（ChunkList）・波形（Waveform）・右ペイン（AsrSettingsPane）の文言から既定のキーの書き込みをなくした。
- ショートカット設定: キーを 1 つずつ外せる（0 個なら「なし」）。「追加」で次に押したキーを足す（同じキーは足さない、4 つまで。コアの検査と同じ上限）。「変更」は今まで通り置き換え。
- 試験: 割り当てでツールチップの文言が変わること。Mock で追加・外すと右ペインのボタンの表記と実際のキーが変わることを確かめた。

### C4（2026-12-11）: 取り込みのドロップと上書きの事前確認

- Backend に任意の `onFileDrop`（Tauri の webview のドロップ）と `pathExists`（Tauri コマンド `path_exists`）を足した。Mock は DOM のドロップからファイル名を拾い、既にあるパスとして試しの 1 件を持つ。
- 取り込み画面: 「1. 音声ファイル」へのドロップで検査を始める（ドラッグ中は枠を表示）。保存先を入力欄で選んだとき、既にあるファイルなら「同じ名前のファイルがあります」の確認を出す（OS のダイアログは自分で確かめるので重ねない）。
- 確認: Mock でドロップ→検査結果の表示、既存パス→確認→「上書きする」で保存先が決まること。

### C5（2026-12-11）: 辞書カテゴリの一括変更・改名と一覧の仮想化

- 契約は変えない。UI が `withCategory` / `renameCategory`（`app/dictionaryTerms.ts`）で一覧を作り直し、`SetDictionaryTerms` で置き換える（規則に合わなければコアが拒否し、理由を出す）。
- 用語の一覧: 各行の選択、「表示中をすべて選択」、「N 語を選択中。カテゴリを ○○ に変更」（空欄は未分類）。カテゴリで絞り込んでいるときは「カテゴリ名を変更」（既にある名前ならまとまる）。
- 仮想化: 200 語を超えたら一覧を高さ 480px のスクロール領域にし、1 行 40px として見えている行（前後 10 行の余白込み）だけを描く。編集欄は一覧の上に出す。
- 試験: 一括変更・改名・表示範囲の計算、2 万語で描く行が 60 未満のこと。Mock のブラウザで 2 万語を流し込み、検索 64ms・全選択 79ms で反応することを確かめた。

### C6（2026-12-11）: 声紋登録の品質条件

- app-core `enroll_quality.rs`: 20 ms ごとの音量から雑音の大きさ（下位 10%）を求め、それより 6 dB 以上（かつ -50 dBFS 以上）の区間を声とみなす。声の合計が 3 秒未満、声（中央値）と雑音の差が 10 dB 未満、上限に張り付いたサンプルが 0.5% を超えるときは登録しない。
- 声紋スレッドは登録の前にこの検査をし、満たさなければストアに触れずに Notice `voiceprintQualityLow`（警告。理由を並べる）を出す。
- UI: `voiceprintEnrollBlocker` が登録できない理由（音声なし・読み取り専用・再認識中・時刻が不確か・3 秒未満・複数話者）を返し、「声紋登録」のツールチップに出す。確認画面に「条件」の行を足した。
- 試験: 品質の単体試験（きれいな声・短い・雑音・音割れ・無音）、間の無い一定の音で登録されず Notice が出ること、理由の文言。
- 閾値は合成音で決めた仮の値。実機の受入（E）で会議の実音声を使って確かめる。

### D2・D3 の決定と B3（2026-12-11）

- D2: 文字送りの速さは「この PC のブラウザ領域」のままにする。表示の好み（文字送り・波形の拡大率・チャンネル別）は PC の画面に依るもので、設定の書き出しや別の PC へ持ち出す対象にしない。アプリ管理 DB は認識や編集の結果に効く設定に使う。
- D3: 画面に出す用語は日本語にそろえる。Segment →「発話」、Chunk →「チャンク」。Rust のメッセージ（拒否の理由・Notice・Undo の名前・試験の期待値）と UI の文言（キーボードショートカットの説明・エラーの案内・Mock）を、日本語の文字列の中だけ機械的に置き換えた。型名・コマンド名・コメントは英語のまま。
- B3: `app/waveformPrefs.ts`（`loadWaveformPrefs` / `saveWaveformPrefs`。壊れた値・範囲外は既定か範囲内に直す）。波形ペインは起動時に読み、変えるたびに保存する。設定の置き場所の一覧に行を足した。Mock のブラウザで、拡大を変えて読み直しても 150% が残ることを確かめた。
