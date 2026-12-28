# Cursor 向け 残課題の検証指示書（2026-12-19）

対象リポジトリ: `cocomohacomo/desktop-asr-app`（`main` の最新。少なくとも `3d272a5` 以降）
位置づけ: 出荷判定（`product-acceptance-2026-12-19.md`）で「条件付き」とした残りを、Cursor が実機で確かめて記録するための指示書。
詳しい手順の正本は `cursor-real-device-verification-plan.md`（以下「計画書」）。本書は **何が残っているか・どの順で・何を見れば合格か** をまとめる。

> **2026-12-23 追記**: 残りの項目と優先順は `acceptance-ledger.md` の「出荷前に残る項目」を見る。§1〜§3 は 2026-12-19 時点の内容で、更新しない。実機の結果は、これまでどおり §4 に足す。

## 0. 前提とやり方

- 実機は Windows 10/11 x64。最低 1 台は「最低要件の PC」（`asr-performance-plan.md` の想定）を使う。
- アプリは main の Release ワークフロー（`workflow_dispatch`）の成果物を使う（NSIS・MSI・持ち運び ZIP・`SHA256SUMS.txt`）。手元ビルドで代える場合はコミット SHA を記録する。
- 各セッションの冒頭で計画書 §2 の環境を記録する。
- 結果は計画書 §7 の表の形式で、本書の末尾「記録」に足す（PASS / FAIL / BLOCKED / NOT RUN）。未実施は未実施と書く。
- 音声・.vdoc を壊すおそれのある試験は必ず複製で行う。
- FAIL は再現手順・ログ・期待と実測を書き、Issue にして本書の記録から参照する。コードは直さない（直すのは別の作業）。

## 1. 現状（2026-12-19 時点）

| 区分 | 状態 |
|---|---|
| 自動試験・静的検査・外部送信なし・第三者ライセンス・CI（Windows/Linux） | ✅ 全部通過（main で毎回） |
| インストーラーの作成 | ✅ Release ワークフローで作成できる（約 544 MB、未署名） |
| 画面幅（360/768/1280）・コントラスト（6 テーマ） | ✅ プレビューで確認済み |
| **Windows 実機の受け入れ** | ❌ **1 件も記録が無い**（出荷の条件） |
| 情報・計測待ちの指摘（NOTIF-001・MW-001・UX-002・ROBUST-004） | 実機か計測で判断待ち |

## 2. 優先順の実施リスト

上から順に行う。P1 が全部済めば出荷判定ができる。

### P1 出荷に必須

| # | 試験 ID（計画書） | 見るところ | 合格の目安 |
|---|---|---|---|
| 1 | DIST-DEVICE-01 | 未署名インストール・SHA-256・SmartScreen・WebView2 なしの PC | ハッシュ一致。「詳細情報→実行」で入る。WebView2 が無くても起動する |
| 2 | AUD-DEVICE-01・04 | マイク録音 30 分以上、録音中の強制終了→再起動 | 音の欠落・重複なし。再起動で復旧の案内が出て、音声が残る |
| 3 | AUD-DEVICE-05 | PC の音（ループバック）の録音 | 会議アプリ・動画の音が録れる。出力レベルが動く |
| 4 | AUD-DEVICE-02・03 | デバイスの抜き差し、ディスク逼迫 | 抜いても落ちない。録れた分は残る。書けないことを知らせる |
| 5 | ED-DEVICE-01〜03 | IME（Microsoft IME）で入力・変換中の確定・キー操作 | 変換中に文字が消えない・二重にならない |
| 6 | ED-DEVICE-05・06 | 認識の確定と編集の競合、元に戻す・やり直し | 本文・時刻・話者がずれない |
| 7 | WIN-DEVICE-01〜04 | ミニウィンドウ、タスクバー、通知、閉じる前の確認と後片付け | 終了後にプロセスが残らない。未保存なら確認が出る |
| 8 | DIST-DEVICE-02〜04 | 上書き更新、アンインストール、持ち運び版 | 設定・辞書・話者・録音が残る（削除を選んだとき以外） |
| 9 | ED-DEVICE-12 | 仕上げ機能（置換・校正・見出しメモ・テーマ・全文コピー・字幕・集中モード・横断検索） | 計画書の各行どおり |
| 10 | ED-DEVICE-13 | 変更履歴と編集者名 | 下の §3.1 も合わせて |

### P2 出荷前にできれば

| # | 試験 ID | 見るところ |
|---|---|---|
| 11 | PERF-DEVICE-04 | 最低要件の PC で、数時間分の文書の編集 1 回の応答（目安 0.1 秒以内に画面が変わる） |
| 12 | PERF-DEVICE-05 | 一括処理の速度（RTF）と、電源につないでいないときの抑制 |
| 13 | UI-DEVICE-01〜04 | 表示スケール 100/125/150/200%、複数モニター、タッチパッド、キーボードだけの操作 |
| 14 | ED-DEVICE-04 | 発話・チャンク境界をまたぐ編集 |
| 15 | §3.2〜3.4 | 直近の UI 変更（設定・タイムライン・引出線） |

### P3 計測・判断の材料

| # | 対象 | やること |
|---|---|---|
| 16 | PERF-DEVICE-01〜03 | 長時間（3 時間以上）の録音・認識でメモリとキューの滞留を記録 |
| 17 | MW-001 | 長時間録音中にミニウィンドウを出したまま、主ウィンドウとの CPU・メモリの差を記録（数万発話で重くなるか） |
| 18 | NOTIF-001 | 持ち運び版（ZIP）でバッチ完了の通知の差出人表示を記録。画面の中の知らせが出ていれば合格 |
| 19 | UX-002 | 取り込み画面で音源を選べないとき、欄の下の理由と画面の知らせが二重に見えるかを記録（見た目の判断材料） |
| 20 | ROBUST-004 | 保存中に電源断・強制終了（VM で）して、.vdoc と退避データが壊れないか（`core-multistage-review-2026-12-17.md`） |

## 3. 直近の変更で実機確認が要るもの

計画書に無い、または足したばかりの項目。プレビュー（ブラウザ）では確認済みなので、**Windows の WebView2・実フォント・DPI での見え方と操作** を見る。

### 3.1 変更履歴と編集者名（ED-DEVICE-13 を補う）

- 設定「変更履歴」で編集者名が空のとき、プレースホルダが Windows のログイン名になっている。
- 本文の修正・分割・結合・話者の割り当て・置換・校正済みを行い、コマンドメニュー（Ctrl+Space）の「この発話の変更履歴…」で、新しい順・操作名・編集者・差分（赤が消えた文字、緑が足した文字）が出る。
- 元に戻す・やり直しも 1 件ずつ増える（過去の記録は変わらない）。
- 保存→閉じる→開き直しても履歴が残る。別のログイン名の PC で直すと、編集者の絞り込みに 2 人目が出る。
- 「変更履歴（全体）…」→「CSV に書き出す」で保存し、Excel で開いて文字化けしない。改行を含む本文が 1 セルに収まる。
- 「変更履歴を記録する」をオフにすると、それ以降は増えない。
- .vdoc を zip として開き、`history/changes.json` の 1 件の本文を書き換えて戻すと「書き換えの跡があります」と出る（ファイルは開ける）。
- 認識し直し（ASR）と話者名の変更は記録されない（仕様）。

### 3.2 設定画面の構成

- ホームの「設定」と編集画面の歯車の両方で確認する。
- 左の一覧が「〈編集中のプロジェクト名〉のみ」（認識と話者）と「全プロジェクト共通」（表示〜設定とデータの管理）に分かれ、最後に「このアプリについて」。
- 「すべて表示」で大分類の見出し 2 つが同じ高さ。見出し横の i にマウスを乗せると説明が出る。項目ごとの範囲バッジは無い。
- 「表示」の中に「テーマとフォント」と「本文とタイムライン」がある（旧「テーマとフォント」の分類は無い）。
- **「音声入力」を開いても固まらない**（以前はホームの設定で固まった。`7520904` で修正）。入力デバイスの一覧が出て、抜き差しで変わる。

### 3.3 タイムライン

- 時刻の数字と色の帯のあいだに大きな空白が無い。1 時間を超える音声では数字の分だけ幅が広がる。
- 上部は「境界を調整」と −・＋ のアイコンだけ（px/秒 の表示は無い）。Ctrl+0 で元の拡大率に戻る。
- ウィンドウ幅を 960px 未満にすると細いタイムラインになり、−・＋ が縦に並ぶ。
- 「境界を調整」が 1 行に収まり、125%・150% の表示スケールでも切れない。

### 3.4 引出線

- 本文を先頭までスクロールするとタイムラインが 00:00 から、末尾までスクロールすると最後まで見え、最初・最後の発話の線がつながる（途中では本文の中央で合う）。
- 線は「帯の右 → 水平 → 斜め → 水平 → 本文」。本文側の折れ点に外枠と同じ色の縦線があり、スクロールするとタイムラインが浮き出して見える。
- スクロール・ドラッグ中に線がちらつかない。高 DPI で縦線が太く・ぼやけて見えない。

## 4. 記録

結果をここに足す（計画書 §7 の形式）。1 行 1 試験。

### セッション（2026-12-19 01:22–01:35 JST）

- 対象コミット: `08934baf5873d15c3e32a2c77c0702d20369baa5`（`origin/main`）
- ビルド: 手元の Vite プレビュー（`pnpm dev`、Mock バックエンド）。Windows の Release 成果物は未使用
- OS: Ubuntu 24.04.5 LTS x86_64（Linux 6.12）。Windows 10/11 ではない
- CPU / メモリ / ディスク: Intel Xeon 4 vCPU / 15 GiB / 空き 247 GiB
- 音声: マイク・ループバックなし（`arecord`/`aplay` なし）
- 画面: 1280×800 と 900×800。OS の表示スケール変更・複数モニターなし
- 入力: Chrome 157。Microsoft IME なし
- 自動試験: `pnpm --filter @desktop-asr/desktop test` 63 ファイル 304 件通過（実機試験の代わりではない）
- 判定者: Cursor（Linux プレビュー）。コードは変更していない

Windows 実機が前提の項目は BLOCKED。プレビューで操作できた UI は、下表の備考にプレビュー結果を書いた。出荷判定の P1 は未完了。

| 試験 ID | 結果 | 対象コミット | 環境 | 証跡 | 備考・Issue |
|---|---|---|---|---|---|
| DIST-DEVICE-01 | BLOCKED | 08934ba | Linux VM | — | Windows の NSIS/MSI・SHA256SUMS・SmartScreen・WebView2 なし PC が無い |
| AUD-DEVICE-01 | BLOCKED | 08934ba | Linux VM | — | マイクが無く、30 分録音ができない |
| AUD-DEVICE-04 | BLOCKED | 08934ba | Linux VM | — | ネイティブ録音中の強制終了・再起動ができない |
| AUD-DEVICE-05 | BLOCKED | 08934ba | Linux VM | — | PC の音（ループバック）が無い |
| AUD-DEVICE-02 | BLOCKED | 08934ba | Linux VM | — | 実入力デバイスの抜き差しができない。プレビューの音声入力一覧は表示できた |
| AUD-DEVICE-03 | BLOCKED | 08934ba | Linux VM | — | ディスク逼迫の録音試験ができない |
| ED-DEVICE-01 | BLOCKED | 08934ba | Linux VM / Chrome | — | Microsoft IME が無い |
| ED-DEVICE-02 | BLOCKED | 08934ba | Linux VM / Chrome | — | IME 変換中の Final 到着を再現できない |
| ED-DEVICE-03 | BLOCKED | 08934ba | Linux VM / Chrome | プレビュー操作 | Windows 実機のキー操作一式は未実施。プレビューでは本文入力・Ctrl+A・Ctrl+Z は動いた |
| ED-DEVICE-05 | BLOCKED | 08934ba | Linux VM | — | 実認識の Final と編集の競合を再現できない |
| ED-DEVICE-06 | BLOCKED | 08934ba | Linux VM / Chrome | `history-undo-redo.png` | 話者の作成・統合・削除の実機一式は未実施。プレビューでは本文の Undo/Redo と話者割当が履歴に残った |
| WIN-DEVICE-01 | BLOCKED | 08934ba | Linux VM | — | ネイティブのミニウィンドウが無い |
| WIN-DEVICE-02 | BLOCKED | 08934ba | Linux VM | — | Windows タスクバーが無い |
| WIN-DEVICE-03 | BLOCKED | 08934ba | Linux VM | — | Windows トースト通知が無い |
| WIN-DEVICE-04 | BLOCKED | 08934ba | Linux VM | — | ネイティブの閉じる確認とプロセス後片付けができない |
| DIST-DEVICE-02 | BLOCKED | 08934ba | Linux VM | — | 上書きインストールができない |
| DIST-DEVICE-03 | BLOCKED | 08934ba | Linux VM | — | アンインストールができない |
| DIST-DEVICE-04 | BLOCKED | 08934ba | Linux VM | — | 持ち運び ZIP の Windows 展開ができない |
| ED-DEVICE-12 | BLOCKED | 08934ba | Linux VM / Chrome | `after-replace-all.png` `after-note.png` `focus-mode.png` `theme-toggled.png` `home-search.png` | 計画書の Windows 実機一式は未実施。プレビューでは Ctrl+A、置換（すべて置換→Ctrl+Z で戻る）、Ctrl+Enter 校正、Alt+N 見出し・メモ、集中モード、テーマ切替、全文コピーは動いた。Yu Gothic 等の実フォントと SRT の Windows 確認は未実施。ホームで「会議」は名前で絞れた。「よろしく」の本文検索は Mock のホーム文書が空のため 0 件 |
| ED-DEVICE-13 | BLOCKED | 08934ba | Linux VM / Chrome | `history-segment.png` `history-undo-redo.png` `csv-done.png` `history-toggle-after.png` | Windows ログイン名・別 PC・Excel・.vdoc 改ざん・保存して開き直しは未実施。プレビューでは編集者プレースホルダ「プレビュー」、本文編集の履歴（追加は緑）、Undo/Redo で件数が増える、CSV 書き出し通知、記録オフ後は増えない、を確認。分割・結合・話者割当もプレビューで実施 |
| PERF-DEVICE-04 | BLOCKED | 08934ba | Linux VM | — | 最低要件の Windows PC が無い |
| PERF-DEVICE-05 | BLOCKED | 08934ba | Linux VM | — | 実機の一括処理と電源条件が無い |
| UI-DEVICE-01 | BLOCKED | 08934ba | Linux VM / Chrome | `timeline-1280.png` `timeline-900.png` | 100/125/150/200% と複数モニターは未実施。プレビューの幅 1280 と 900 では操作できた |
| UI-DEVICE-02 | BLOCKED | 08934ba | Linux VM | — | タッチパッドのピンチが無い |
| UI-DEVICE-03 | BLOCKED | 08934ba | Linux VM / Chrome | `leaders-top.png` `leaders-bottom.png` | 実機長文の本試験は未実施。プレビューの 30 分・300 発話は先頭から末尾までスクロールできた |
| UI-DEVICE-04 | BLOCKED | 08934ba | Linux VM / Chrome | `keyboard-settings.png` | Windows 実機のキーボード一式は未実施。プレビューでは Ctrl+, で設定が開き、Esc で閉じ、フォーカス枠が見えた |
| ED-DEVICE-04 | BLOCKED | 08934ba | Linux VM / Chrome | `after-real-merge.png` | 実機の境界またぎ本試験は未実施。プレビューでは Shift+Enter で分割、Ctrl+A のあと 3 発話を 1 件に結合できた |
| §3.2 設定 | FAIL | 08934ba | Linux プレビュー | `home-settings.png` `home2-infotip-pc.png` `home2-audio-input.png` `editor-settings.png` `editor-audio-input.png` | ホーム設定の左一覧は「この PC」「アプリ共通」「このアプリについて」。見出しの行の高さは 36px で一致。項目バッジなし。「表示」にテーマとフォント・本文とタイムライン。音声入力は固まらず一覧が出た。歯車でも同様。期待は i にホバーで説明。実測はホバーでは出ず、クリックで「この PC だけに保存します。」等が出た。Issue: https://github.com/cocomohacomo/desktop-asr-app/issues/106 （コードは直していない） |
| §3.3 タイムライン | PASS | 08934ba | Linux プレビュー 1280/900 | `timeline-1280.png` `timeline-zoomed.png` `timeline-900.png` | 数字と帯のあいだに大きな空白なし。上部は「境界を調整」と −＋ のみ。px/秒なし。Ctrl+0 で拡大前の目盛りに戻る。900px で細いタイムライン、−＋ が縦並び。1 時間超の幅と 125/150% は BLOCKED（Mock は 30 分、DPI 変更不可） |
| §3.4 引出線 | PASS | 08934ba | Linux プレビュー | `leaders-top.png` `leaders-mid.png` `leaders-bottom.png` | 先頭で 00:00、末尾で 30:00 まで見え線がつながる。形は水平→斜め→水平。本文側に外枠色の縦線。スクロール・ドラッグ中も線は消えない。高 DPI のにじみは BLOCKED |
| §3.1 変更履歴（プレビュー） | PASS | 08934ba | Linux プレビュー | 上記 ED-DEVICE-13 の画面 | Windows 固有の項目は ED-DEVICE-13 のとおり BLOCKED |
| PERF-DEVICE-01 | BLOCKED | 08934ba | Linux VM | — | 3 時間以上の実録音ができない |
| PERF-DEVICE-02 | NOT RUN | 08934ba | Linux VM | — | 未実施 |
| PERF-DEVICE-03 | NOT RUN | 08934ba | Linux VM | — | 未実施 |
| MW-001 | BLOCKED | 08934ba | Linux VM | — | 長時間録音とミニウィンドウの計測ができない |
| NOTIF-001 | BLOCKED | 08934ba | Linux VM | — | 持ち運び版の Windows 通知が無い |
| UX-002 | BLOCKED | 08934ba | Linux プレビュー | `import.png` | 取り込み画面は開け、マイク/PC の音を選べた。音源を選べないときの理由の二重表示は再現できなかった |
| ROBUST-004 | BLOCKED | 08934ba | Linux VM | — | Windows の保存中電源断ができない |

### FAIL の詳細（§3.2 見出しの説明）

- 再現: ホームの設定、または編集画面の歯車 → 「すべて表示」→ 見出し横の i にマウスを乗せる
- 期待: 説明が出る
- 実測: ホバーでは吹き出しが出ない。クリックすると「この PC だけに保存します。」「すべてのプロジェクトに効きます。…」が出る
- 影響: 説明自体はクリックで読める。ホバー前提の手順とは違う
- Issue: https://github.com/cocomohacomo/desktop-asr-app/issues/106
- 対象コミット: `08934baf5873d15c3e32a2c77c0702d20369baa5`
- 対応: `411bbe9` でマウスを乗せると説明が出るように修正（押すと出したまま、キーボード・タッチは押して出す）。Windows 実機での再試験は未実施

### セッション（2026-12-19 02:10–06:52 JST）

- 対象コミット: `348949beb233fee628764751610cfac519825957`（`origin/main`。取得時に作業ツリーは clean だった）
- 機能確認のビルド: 手元の current-main 持ち運び版 `D:\DX\verify-win-2026-12-19\portable\desktop-asr.exe`（SHA-256 `10FBB70BB27762C0A94AF6481982D80E9E80B2945A043F177DF4056E34167C05`）。この版には `asr\models\seibunka\kana_kanji.tsv` がある
- 配布確認の成果物: Release run `50263859548`、コミット `4399364e3a51c5198754fd586f250399a6d968e5`（current-main より前）。NSIS `407ed514466eac4dc612faa56d786521fe8c4d3a702d29fba8ff3e2477621435`、MSI `24dcd01c4e644a6dcef0979844c52aa2d6b89ca8c7155b5b94100ec0184f979e`、持ち運び ZIP `5d5ef6aa876f04d67be070c35ab1a5ce2ea8170e80c798f588aa653074a3484e`。いずれも `SHA256SUMS.txt` と一致。NSIS は未署名
- OS: Windows 10 Enterprise LTSC、Version 10.0.17763、Build 17763
- 端末: NEC PC-VKM17DZQ7、Intel Core i5-10310U、メモリ 7.8 GB。C: 空き 46.3 GB、D: 空き 159.8 GB
- 音声: Realtek の内蔵マイクとスピーカー。ループバックは既定の出力 `スピーカー (Realtek High Definition Audio)`、2 ch、48 kHz
- 画面: 1920×1080、DPI 96（100%）、モニター 1 台（DISPLAY1）
- 入力: 日本語 Microsoft IME。ログイン名 `管理者`。WebView2 `159.0.4402.55`。Excel（Office 16）
- 電源: AC 接続、電源プラン ECO
- 判定者: Cursor（Windows 実機）。製品コードは変更していない
- 証跡: `media/verify-win-2026-12-19/`（Project の Agent Store）
- Issue: FAIL の起票は GitHub API が `403 Resource not accessible by personal access token` で失敗した。下の FAIL 詳細に再現・期待・実測・コミットを書いた

Linux セッションの表は上書きしていない。Windows で確認できた項目だけを下に足す。P1 は FAIL が残るため、出荷判定はできない。

2026-12-19 04:28–06:52 JST に、前回 NOT RUN だった P1 の ED-DEVICE-02、ED-DEVICE-03、ED-DEVICE-05、ED-DEVICE-06、WIN-DEVICE-03、ED-DEVICE-12、DIST-DEVICE-02 を同じ PC で続けた。機能確認は同じ持ち運び版（SHA-256 `10FBB70BB27762C0A94AF6481982D80E9E80B2945A043F177DF4056E34167C05`、対象コミット `348949beb233fee628764751610cfac519825957`）。製品コードは変更していない。

2026-12-19 06:55 JST 以降に、WIN-DEVICE-03 の FAIL を引用証跡と照合し直した。イベントログの AUMID `app.desktop-asr.desktop` と、画面に出た差出人は分けた。トースト画面に差出人の文字は無く、アクションセンターの引用画面にも Desktop ASR の差出人は無い。画面の差出人がアプリ名であることは観測できなかったため、判定は FAIL のままにした。件数は変えていない。

| 試験 ID | 結果 | 対象コミット | 環境 | 証跡 | 備考・Issue |
|---|---|---|---|---|---|
| DIST-DEVICE-01 | FAIL | 4399364（成果物） | Windows 実機 | `installer-done.png` `installed-launch.png` `overwrite-installed-launch.png` | ハッシュは一致。未署名 NSIS はユーザー領域へ入り、起動した。SmartScreen の「詳細情報→実行」は画面に出なかった（抽出直後は Zone.Identifier なし。ZoneId=3 を付けた再試行でも警告画面は未観測）。WebView2 なしの PC は BLOCKED。起動時に `seibunka_unavailable`（`kana_kanji.tsv` なし）。current-main の手元持ち運び版ではこの警告は出ていない。MSI はハッシュのみ。Issue 未起票（API 403） |
| AUD-DEVICE-01 | FAIL | 348949b | Windows 実機・マイク | `recording-30min-desktop.png` | 2026-12-19 02:35:39 JST 開始、03:20:09 JST に強制終了。ジャーナルは 48 kHz・2 ch・2670.034 秒、欠落 0、重複 0。30 分以上の録音自体は残った。停止操作が戻らず、タイトルの時間も止まったため強制終了した。Issue 未起票（API 403） |
| AUD-DEVICE-04 | FAIL | 348949b | Windows 実機 | `recovery-after-kill.png` `recovery-opened.png` `recovery-timeline-end.png` `recovery-loopback-retest.png` | 強制終了後、ホームに有効長 44:30 の残った録音が出た。復旧して開くと「復旧したプロジェクトを開きました」のあと編集画面は「音声がありません」。2026-12-19 04:14 JST に有効長 1:10 のジャーナルでも同じ。編集を戻した別操作では本文は出たが、タイムライン末尾は約 1:34:30。ジャーナルファイル自体は残っている。Issue 未起票（API 403） |
| AUD-DEVICE-05 | FAIL | 348949b | Windows 実機・ループバック | `loopback-after-stop.png` `core-hung-after-loopback.png` `audio-input-retest.png` | PC の音を選べ、レベル表示は動いた。ジャーナルは 70.092 秒、欠落 0、重複 0。停止後のタイムラインは 03:00 まであり、ジャーナルの長さと合わない。停止後、設定の音声入力が「確認中...」のまま止まった。ヘッドホン切替と Bluetooth 通話は NOT RUN。Issue 未起票（API 403） |
| AUD-DEVICE-02 | BLOCKED | 348949b | Windows 実機 | `audio-input-retest.png` | 音声入力の一覧は出て、画面は固まらなかった。入力は内蔵マイクで、録音中の抜き差しができない |
| AUD-DEVICE-03 | BLOCKED | 348949b | Windows 実機 | — | ディスクを逼迫させる試験は、この PC のデータを壊すおそれがあるため実施していない |
| ED-DEVICE-01 | PASS | 348949b | Windows 実機・Microsoft IME | `ime-app-compose-cdp.png` `ime-app-cand-open.png` `ime-app-cand-committed.png` `ime-app-after-cancel.png` `ime-app-reconvert.png` | 変換中に `にほんご` が出て、候補から `漢字して` を一度だけ確定できた。Esc の取消では本文が変わらず、再変換の候補が出て、2 回目の Esc で元の文字に戻った |
| ED-DEVICE-02 | PASS | 348949b | Windows 実機・Microsoft IME・PC の音 | `ed02-final-during-compose.png` `ed02-compose-committed.png` `ed02-final-during-compose-cancel.png` `ed02-compose-cancelled.png` | 変換中の `にほんご` のあいだに Final `次の議題は来週の予定です。` と `資料は今日中に共有してください。` が届いても、変換中の文字は下線のまま残った。Enter で `にほんご` は一度だけ確定した。別の変換 `かいぎ` のあいだに Final が届いたあと Esc すると、`かいぎ` は消え、元の本文と新しい Final が残った。録音停止後の再認識で、一部の確定文は後から書き換わった。判定は変換中と確定・取消の直後の画面による |
| ED-DEVICE-03 | BLOCKED | 348949b | Windows 実機 | `ed03-shift-select-retest.png` `ed03-paste-retest.png` | →← でキャレットが 0→1→0、Shift+→ で `う` と `うん`、End でキャレット 20、Home で 0、Ctrl+→ で 2、Ctrl+← で 0。Delete で `うん` が消え、元に戻すと戻った。マウスと Shift 選択はどちらも `ん日本`。貼り付けで末尾に `貼` が入った。長押しによる範囲選択の加速は、キーを押し続ける人がこの場にいないため確認していない。合成の押しっぱなしでは選択が増えなかった |
| ED-DEVICE-05 | PASS | 348949b | Windows 実機・PC の音 | `ed05-editing-before-final.png` `ed05-final-during-edit.png` `ed05-composing-before-final.png` `ed05-final-during-compose.png` `ed05-compose-cancelled-after-final.png` | 先頭発話を `共和会議の予定を確認します。X` まで直している途中に Final `編集中の確認です。` と `新しい発話は後ろに追加してください。` が届き、編集中の文字と `話者1 00:38〜00:44` は残った。`次の議題はゼノンです。` で `にほんご` を変換中に Final `編集中に届いた確定です。` と `返還は、そのまま残してください。` が届いても、変換中の文字とフォーカスは残った。Esc のあと本文は `次の議題はゼノンです。` に戻り、新しい Final は後ろに残った。認識が「変換」を「返還」にしたのは認識結果であり、編集の上書きではない |
| ED-DEVICE-06 | PASS | 348949b | Windows 実機 | `ed06-speakers-created.png` `ed06-speaker-renamed.png` `ed06-bulk-assigned.png` `ed06-merged.png` `ed06-mixed-undo-speakers.png` `ed06-retest-delete-confirm-b.png` `ed06-retest-b-gone.png` `ed06-retest-delete-undo-click.png` `ed06-retest-delete-redo-click.png` | `p1-edit.vdoc` で検証話者Aと検証話者Bを作り、A を検証話者A改に改名し、2 発話を検証話者A改へ一括割当し、検証話者Bを統合した。本文の Undo と話者操作を混ぜたあと、話者1 に 2 発話、検証話者A改と検証話者Bは 0 発話だった。2026-12-19 06:47 JST までに検証話者Bを削除し、一覧から消えた。ツールバーの元に戻すで検証話者Bが戻り、やり直しで再び消えた。話者1 の 2 発話は残った |
| WIN-DEVICE-01 | FAIL | 348949b | Windows 実機 | `mini-window-retest-desktop.png` | 小窓は開き、タイトルは「録音 — Desktop ASR」、大きさは約 396×167。中身は白いまま。CDP では `about:blank`。録音・停止と「本体のウィンドウを開く」は画面が出ないため確認できない。Issue 未起票（API 403） |
| WIN-DEVICE-02 | FAIL | 348949b | Windows 実機 | `recording-30min-desktop.png` `loopback-after-stop.png` | 録音中の時間表示とタイムラインが、ジャーナルの実時間と合わない。長時間録音ではタイトルの時間が止まった。タスクバーの赤い帯は、縮小表示ではっきり確認できなかった。バッチの進み具合は NOT RUN。Issue 未起票（API 403） |
| WIN-DEVICE-03 | FAIL | 348949b | Windows 実機・インストール版 | `win03-hotword-applied.png` `win03-hotword-spoken.png` `win03-installed-batch-done.png` `win03-installed-toast-desktop.png` `win03-installed-action-center.png` `win03-installed-action-center-retest.png` | 録音中にホットワード `ゼノン` を足すと「反映済み」が出て、次の確定は `ゼノンの確認をお願いします。` と `次の議題はゼノンです。` だった。インストール版のバッチ 1 件は完了し、Windows のトーストが 1 回出た。`win03-installed-toast-desktop.png` のトーストはアイコン、題 `バッチ文字起こしが完了しました`、本文だけで、差出人の文字は `Desktop ASR` も `app.desktop-asr.desktop` も無い。同じ画面の `Desktop ASR` はアプリの題とサイドバーである。`win03-installed-action-center.png` ではアクションセンターが開いていない。`win03-installed-action-center-retest.png` のアクションセンターにある差出人は `Cursor` と `Google Chrome` で、Desktop ASR の通知は無い。イベントログの AUMID は別件で、2026-12-19 06:15:03 JST に toast 902 を `app.desktop-asr.desktop` へ 1 件配送した。画面の差出人がアプリ名であることは観測できなかった。Issue 未起票（API 403） |
| WIN-DEVICE-04 | FAIL | 348949b | Windows 実機 | `close-confirm.png` `recovery-after-unsaved-close.png` | 別の未保存状態では確認が出て、キャンセルで閉じなかった。2026-12-19 04:13 JST の再試験では、本文を `xz` まで確定したあともヘッダーは「保存済み」で、閉じても確認が出なかった。`.vdoc` は更新されず、再起動後に未保存の編集が残った。何もない状態の終了ではログに「終了: コアを止めています」が残り、プロセスは残らなかった。保存して終了、録音中の終了、境界調整のキー操作は NOT RUN。Issue 未起票（API 403） |
| DIST-DEVICE-02 | PASS | 4399364 → 348949b | Windows 実機 | `dist02-old-settings-changed.png` `dist02-old-dict.png` `dist02-old-speaker-renamed.png` `dist02-old-after-rerecog.png` `dist02-new-launch.png` `dist02-new-settings.png` `dist02-new-dict.png` `dist02-new-speaker.png` `dist02-old-vdoc-opened.png` | 旧 NSIS SHA-256 `407ED514466EAC4DC612FAA56D786521FE8C4D3A702D29FBA8FF3E2477621435` を入れ、戻す秒数を 5 秒、聞き直しを 0.50×、辞書に `更新確認語`、話者 `高橋` を `更新話者` にし、未保存の録音を残して終了した。新 NSIS SHA-256 `CCBBE01562DC00D95A20A287F708CB96097027E96FAFFE0137322E0ACF2A4347` のあと、設定・辞書・話者は残り、ホームに有効長 0:39 の録音と未保存の編集の復旧案内が出た。旧 `dist02-old.vdoc` は開けた。更新後の exe は `%LOCALAPPDATA%\Desktop ASR\desktop-asr.exe`、SHA-256 `7F865BC991B6B51034BBAB6F6D6BAA3EFAA17ABF3A59D32F90154CF6873F5684`。持ち運び版のハッシュとは一致しない。復旧して開いた本文と音声は、この項目の合格条件には含めていない |
| DIST-DEVICE-03 | PASS | 4399364 | Windows 実機 | `uninstall-start.png` `uninstall-done.png` | 削除チェックは既定でオフ。チェックせずにアンインストールすると、実行ファイルは消え、`%LOCALAPPDATA%\app.desktop-asr.desktop` とサンプル `.vdoc` は残った。アンインストール後の再インストールと、削除チェックありのアンインストールは、インストーラ起動が戻らず NOT RUN |
| DIST-DEVICE-04 | PASS | 4399364 | Windows 実機 | `portable-official-launch-desktop.png` `portable-official-moved-desktop.png` `portable-official-update-desktop.png` | ZIP を展開して起動すると、データは exe の隣の `data` に入り、ログに持ち運び版と出た。フォルダを移しても、移した先の `data` で起動した。新しい展開先へ `data` を移すと、以前のログを引き継いで起動した。公式 ZIP でも起動時に `kana_kanji.tsv` なしの警告が出た |
| ED-DEVICE-12 | PASS | 348949b | Windows 実機 | `ed12-ctrl-a-retest.png` `ed12-ime-ctrl-a-retest.png` `ed12-dictionary.png` `ed12-copy-all-retest.png` `ed12-focus-mode.png` `ed12-focus-mode-restored.png` `ed12-home-search-opened-retest.png` `ed12-slow-toggle.png` `ed12-font-retest.png` `ed12-rewind-merged-typed.png` `ed12-rewind-merged-resumed.png` | Ctrl+A で本文が選ばれ、Shift+↑↓ で範囲が変わり、変換中の Ctrl+A は文書を選ばなかった。辞書に `置換語` と `日本語置換語` が増えた。全文コピーに見出しとメモが入った。集中モードでタイムラインが消え、戻すと位置が残った。ホーム検索の本文ヒットから `p1-edit.vdoc` が開いた。Ctrl+Shift+Space で 0.75 倍速と等速が切り替わった。Yu Gothic UI、Meiryo、BIZ UDPGothic が実際のフォントとして使われた。SRT は設定の 6 文字で分かれた。`multi_spk_synth_16k.vdoc` の発話を結合して `話者1 00:04〜00:10` にし、再生中に `q` を打つと止まった。停止時の時計は `00:00:10.466`、再開直後は `00:00:08.926`。設定の戻す秒数は 2 秒 |
| ED-DEVICE-13 | FAIL | 348949b | Windows 実機・Excel | `settings-editor-name-retest.png` `history-tamper-warning.png` `history-record-off.png` `history-after-record-off-edit.png` `excel-history-csv-wide.png` | 履歴は新しい順で、編集者は `管理者`。差分、保存して開き直し、記録オフ、改ざん警告、Excel の日本語は確認できた。編集者名が空のとき、欄の値もプレースホルダも `管理者` で、空欄のプレースホルダにはなっていない。改行を含む本文の 1 セル、名前を入れて再起動、別ログイン名は未完了または BLOCKED。Issue 未起票（API 403） |
| PERF-DEVICE-04 | FAIL | 348949b | Windows 実機 | edit_bench の出力 | `edit_bench 10000 100000`。1 万発話の本文編集は中央値 36.316 ms。10 万発話は中央値 405.434 ms、最大 518.734 ms。目安の 0.1 秒と、`performance.md` の Linux 中央値 120 ms を超える。数時間の実文書での画面応答は NOT RUN。Issue 未起票（API 403） |
| PERF-DEVICE-05 | NOT RUN | 348949b | Windows 実機 | — | 一括処理 5 本の速度は未実施。バッテリーを外す操作は、この場に人がいないため BLOCKED |
| UI-DEVICE-01 | BLOCKED | 348949b | Windows 実機 100% | — | 100%・1920×1080 では操作できた。125/150/200% はサインアウトが要るため変更していない。モニターは 1 台 |
| UI-DEVICE-02 | BLOCKED | 348949b | Windows 実機 | — | タッチパッドのピンチは、この場で操作する人がいない |
| UI-DEVICE-03 | NOT RUN | 348949b | Windows 実機 | — | 長文・大量 Segment の本試験は未実施 |
| UI-DEVICE-04 | NOT RUN | 348949b | Windows 実機 | `keyboard-ctrl-comma.png` `keyboard-after-esc.png` | Ctrl+, で編集画面の設定が開き、Esc で閉じた。主要な操作をマウスなしで一通り行う試験は未実施 |
| ED-DEVICE-04 | NOT RUN | 348949b | Windows 実機 | — | 発話・チャンク境界をまたぐ編集の本試験は未実施 |
| §3.2 設定 | PASS | 348949b | Windows 実機・WebView2 | `infotip-hover-retest.png` `audio-input-retest.png` | 「すべて表示」で「この PC」「アプリ共通」の見出し高さは 36px。「表示」にテーマとフォント、本文とタイムラインがある。i にマウスを乗せると「この PC だけに保存します。」が出た。音声入力を開いても固まらず、デバイス表示が出た。Linux の Issue 106 は、この実機では再現しなかった |
| §3.3 タイムライン | NOT RUN | 348949b | Windows 実機 100% | `loopback-after-stop.png` | 100% の編集画面でタイムラインは見えた。幅 960px 未満、1 時間超の幅、125/150% は、この Windows セッションでは取り直していない。1 時間超に見える録音タイムラインは、長さ自体がジャーナルと合わない |
| §3.4 引出線 | PASS | 348949b | Windows 実機 100% | `settings-editor-name-retest.png` `keyboard-after-esc.png` | 100% では、帯から本文へ線がつながり、本文側に折れが見える。高 DPI のにじみは BLOCKED |
| PERF-DEVICE-01 | NOT RUN | 348949b | Windows 実機 | — | 3 時間以上の録音と、メモリ・キューの定期記録は未実施。44 分の録音は AUD-DEVICE-01 |
| PERF-DEVICE-02 | NOT RUN | 348949b | Windows 実機 | — | 未実施 |
| PERF-DEVICE-03 | NOT RUN | 348949b | Windows 実機 | — | 未実施。2 回目の起動ではプロセスは 1 つのままだったが、前面に出るかは画面で確認していない |
| MW-001 | BLOCKED | 348949b | Windows 実機 | `mini-window-retest-desktop.png` | ミニウィンドウの中身が出ないため、長時間の CPU・メモリ差を測れない |
| NOTIF-001 | NOT RUN | 4399364 | Windows 実機 | — | 持ち運び版のバッチ完了通知は未実施 |
| UX-002 | NOT RUN | 348949b | Windows 実機 | — | 音源を選べないときの二重表示は未実施 |
| ROBUST-004 | BLOCKED | 348949b | Windows 実機 | — | 保存中の電源断は、この実機では行っていない |

件数: PASS 10、FAIL 10、BLOCKED 7、NOT RUN 10。

### FAIL の詳細（Windows 実機）

Issue は作成できなかった。GitHub の Issue 作成が `403 Resource not accessible by personal access token` で拒否された。コードは直していない。

#### 録音の復旧で音声が出ない

- 再現: マイクまたは PC の音で録音し、強制終了または停止のあと再起動する。ホームの「復旧して開く」
- 期待: 録音した音声が残り、再生できる
- 実測: 知らせは復旧成功と出るが、編集画面は「音声がありません」。ジャーナルはディスクに残る
- 対象コミット: `348949beb233fee628764751610cfac519825957`

#### 録音のタイムラインがジャーナルの長さと合わない

- 再現: PC の音で約 70 秒録音して停止する。またはマイクで 30 分以上録音する
- 期待: 表示時間とタイムラインが録音の実時間と合う
- 実測: ループバックのジャーナルは 70.092 秒なのに、停止後のタイムラインは 03:00 まであった。マイク録音のジャーナルは 2670.034 秒（44:30）なのに、復旧後に本文が出た操作ではタイムライン末尾が約 1:34:30 だった
- 対象コミット: `348949beb233fee628764751610cfac519825957`

#### 録音停止や復旧のあとコアが応答しない

- 再現: 30 分以上の録音を停止する。またはループバック停止後に音声入力を開く。または復旧を開く
- 期待: 操作のあと画面が戻る
- 実測: 停止が戻らない、設定が「確認中...」のまま、文書スナップショットが 10 秒で戻らない、があった。毎回ではない
- 対象コミット: `348949beb233fee628764751610cfac519825957`

#### ミニウィンドウが白い

- 再現: 編集画面で録音のミニウィンドウを開く
- 期待: 録音ボタン、時間、最新の 1 行が出る
- 実測: 小窓は開くが中身が白い。CDP では `about:blank`
- 対象コミット: `348949beb233fee628764751610cfac519825957`

#### Release 成果物にかな漢字表が無い

- 再現: Release run 50263859548 の NSIS または持ち運び ZIP を起動する
- 期待: ASR の警告なしで起動する
- 実測: `kana_kanji.tsv` が無く、`seibunka_unavailable` の警告が出る。同じ PC の current-main 持ち運び版には表がある
- 対象コミット: 成果物 `4399364e3a51c5198754fd586f250399a6d968e5`

#### 編集者名が空欄のプレースホルダにならない

- 再現: 編集者名を未設定のまま、設定の変更履歴を開く
- 期待: 空のとき、プレースホルダにログイン名が出る
- 実測: 欄の値が `管理者`。空にしてフォーカスを外すと `管理者` に戻る
- 対象コミット: `348949beb233fee628764751610cfac519825957`

#### 未保存なのに保存済みと出て、閉じる確認が出ない

- 再現: 保存済み `.vdoc` の本文を直し、確定してから主ウィンドウを閉じる
- 期待: 未保存なら終了確認が出る
- 実測: ヘッダーは「保存済み」のまま確認なしで終了した。ファイルは更新されず、再起動後に未保存の編集が残った
- 対象コミット: `348949beb233fee628764751610cfac519825957`

#### 10 万発話の編集が 0.1 秒を超える

- 再現: `cargo run --release -p app-core --example edit_bench -- 10000 100000`
- 期待: 目安 0.1 秒以内。Linux の記録では 10 万発話の本文編集が中央値 120 ms
- 実測: この PC では 10 万発話の本文編集が中央値 405.434 ms
- 対象コミット: `348949beb233fee628764751610cfac519825957`

#### バッチ完了トーストの差出人が画面に出ていない

- 再現: current-main の NSIS で更新したインストール版で、音声 1 件のバッチを最後まで処理する
- 期待: Windows の通知が 1 回出て、画面の差出人がアプリ名 `Desktop ASR` である
- 実測: トーストは 1 回出た。`win03-installed-toast-desktop.png` では差出人の文字が無く、題と本文だけだった。画面上の `Desktop ASR` はアプリ窓の表示である。アクションセンターの再撮影では Desktop ASR の通知が残っておらず、差出人 `Desktop ASR` は出ていない。イベントログは toast 902 を AUMID `app.desktop-asr.desktop` へ配送した。この AUMID は画面の差出人表示ではない。録音中のホットワード追加と「反映済み」は確認できた
- 対象コミット: `348949beb233fee628764751610cfac519825957`

### 是正と再試験の依頼（2026-12-19 Windows の FAIL への対応）

Windows 実機の FAIL を次のように直した。**再試験は下の表の項目だけでよい。** Claude Code（CLI）で行う手順と指示文は `claude-cli-windows-retest-2026-12-19.md`。 対象は是正を入れた main の最新コミット。Release の成果物で試す項目は、Release ワークフローを main で手動実行してから試す。

| FAIL | 原因 | 是正 | 再試験 |
|---|---|---|---|
| 未保存なのに保存済み、閉じる確認が出ない（WIN-DEVICE-04） | 本文の編集・元に戻す・やり直しで保存の状態が変わっても、コアが状態の知らせ（`StatusChanged`）を送っていなかった | 保存の状態が変わったコマンドのあとに、状態とプロジェクトの知らせを必ず送る。回帰試験 `保存したあとの本文編集で未保存の知らせが届く` | 保存済みの `.vdoc` の本文を直す → ヘッダーが「未保存」になる → 主ウィンドウを閉じると確認が出る。元に戻すで保存時の内容に戻すと「保存済み」に戻る |
| 編集者名の欄にログイン名が入る（ED-DEVICE-13） | 設定の表示に「実際に残る名前」を渡していた | 決めた名前だけを渡す（未設定は空）。ログイン名はプレースホルダだけに出る | 未設定で開くと欄は空、薄い字でログイン名。空にしてフォーカスを外しても空のまま。履歴の編集者はログイン名 |
| ミニウィンドウが白い（WIN-DEVICE-01） | ミニウィンドウを作るコマンドが同期で、Windows では主のスレッドと取り合いになる（Tauri の既知の制約） | コマンドを非同期にした | 編集画面からミニウィンドウを開く → 録音ボタン・時間・最新の 1 行が出る。開き直し・閉じるも確認 |
| Release にかな漢字表が無い（DIST-DEVICE-01/04） | Windows の ASR の取得・梱包の手順が `kana_kanji.tsv` を作らない（git にも無い） | Release で `fetch_text_assets.py --only seibunka` を実行して作る。同梱の段階で表と NOTICE が無ければ止める。Mozc の NOTICE も `licenses` に入れる | Release の NSIS と持ち運び ZIP を起動して `seibunka_unavailable` の警告が出ない。`asr\models\seibunka\kana_kanji.tsv` がある |
| 復旧すると「音声がありません」（AUD-DEVICE-04） | 新しい文書を UI へ送ったあとに音声を付けていた。差分の知らせは音声の情報を運ばないので、UI は音声なしのままだった | 音声を付けたあと、文書全体を送り直す（復旧・録音の開始・録音の停止） | 録音を強制終了 → 再起動 → 復旧して開く → 再生できる。タイムラインの末尾がジャーナルの長さと合う |
| タイムラインがジャーナルより長い（AUD-DEVICE-01/05） | 上と同じ。UI は音声の情報が無いと 16 kHz とみなすので、48 kHz の録音の位置が 3 倍に伸びた（70 秒の録音で認識済み約 60 秒 → 3:00） | 上と同じ | PC の音で約 70 秒録音して停止 → タイムラインの末尾が約 1:10。マイクで数分録音しても同じ |
| 停止・復旧のあとコアが応答しない（AUD-DEVICE-01/05） | 実機の記録だけでは確定できない。共通点は録音デバイスのストリームの開閉で、開くのを待つ・片付けを待つ処理に上限が無く、OS 側が戻らないとコアまで止まる | デバイスを開く待ちを 10 秒、片付けの待ちを 3 秒で打ち切る。打ち切ったら「録音デバイスが応答しません」を出すか、片付けを待たずに先へ進む | 30 分以上の録音の停止、ループバック停止のあと設定の音声入力を開く、復旧して開く。それぞれ画面が戻るか。戻らなければ、その時刻と操作を記録する（まだ止まるなら別の原因） |

既知の制約として記録し、出荷を止めないもの（`product-acceptance-2026-12-19.md`）：

- 10 万発話の編集が 0.1 秒を超える（PERF-DEVICE-04）。i5-10310U で中央値 405 ms。1 万発話は 36 ms。製品の想定は 1 本あたり数時間（1 万発話前後）。
- バッチ完了トーストの差出人が出ない（NOTIF-001）。Windows 10 1809 の通知は AUMID へ届いており、差出人の表示は OS の版とショートカットの登録に依る。題と本文は出る。
- SmartScreen の警告を確認できなかった。ダウンロードの印（Mark of the Web）が付いていなかったため。署名なしで配る方針は変えない。案内は `distribution.md`。

### セッション（2026-12-19 19:06–20:02 JST、是正後の再試験）

- 対象コミット: `81325d4bac95b0ff5c3a271e8959fb158f1757cc`（`origin/main`。取得時に作業ツリーは clean だった）
- 機能確認のビルド: この PC で作った current-main の持ち運び版 `D:\DX\verify-win-retest-2026-12-19b\portable\desktop-asr.exe`（SHA-256 `98054C5D3584F13B8530E413969D6B0072193026294684CA94AB6E669F75EEB4`）。ZIP は `desktop-asr-0.1.0-windows-x64-portable.zip`（SHA-256 `DDC06D059F3C340290DA1BD2CDB775A74608DE3375FDC3B2908E29EE6B3D759C`）。`pnpm --filter desktop build` → `cargo build --release -p desktop-asr --features tauri/custom-protocol` → `tools\package\pack-portable.ps1`。ASR 一式は前回のステージを写し、修正で必須になった `licenses\mozc_dictionary_oss.NOTICE.txt` を `stage-asr.ps1` と同じく `models\seibunka\NOTICE` から足した（`check-asr-bundle.mjs` OK、57 ファイル）。`asr\models\seibunka\kana_kanji.tsv` あり、起動ログに `seibunka` の警告なし
- 配布確認の成果物: なし。`81325d4` の Release（run `50472577569`、workflow_dispatch）は「Fetch English model」で失敗した（下の「Release が英語モデルの照合で止まる」）
- OS・端末・音声・画面・入力: 前回のセッション（02:10–06:52）と同じ PC・同じ Realtek の内蔵マイクとスピーカー。ループバックは既定の出力 `スピーカー (Realtek High Definition Audio)`、2 ch、48 kHz。WebView2 のデバッグ接続（`--remote-debugging-port=9222`）で画面を読み、操作した
- PC の音: `ja_meeting_synth_16k.wav` をスピーカーで繰り返し再生した。マイク録音は部屋の音
- 強制終了: `Stop-Process -Force`（タスクマネージャーの「タスクの終了」と同じ TerminateProcess）。閉じる操作: 主ウィンドウへ `WM_CLOSE`（× と同じ閉じる要求）。IME: `keybd_event` で実キー（VK_KANJI と英字）を送り、Microsoft IME が変換した
- 判定者: Claude Code（CLI、Windows 実機）。製品コードは変更していない
- 証跡: スクリーンショットは `D:\DX\verify-win-retest-2026-12-19b\shots\`、操作の記録は同じフォルダの `*-rec.txt`・`aud01-stop.txt`・`aud01-titles.txt`（リポジトリには入れない）

前のセッションの表は書き換えていない。対象は台帳の「是正済み・再試験待ち」と ED-DEVICE-02 の再確認だけ。

| 試験 ID | 結果 | 対象コミット | 環境 | 証跡 | 備考 |
|---|---|---|---|---|---|
| AUD-DEVICE-01 | PASS | 81325d4 | Windows 実機・マイク | `aud01-stop.txt` `aud01-titles.txt` `aud01-close-confirm.png` `aud01-recovery-candidate.png` | 19:30:21 開始、20:00:51 に停止。停止は 0.35 秒で戻り、8 秒を超えなかったので「録音の停止を待っています」は出ていない。ジャーナルは 48 kHz・2 ch・1830.444 秒、欠落 0、重複 0。タイムラインの帯は 7346 px（1 秒 4 px で約 30:36）。停止後すぐ設定の音声入力を開くと、内蔵マイクの表示が出て「確認中...」にならなかった。保存せずに終了すると確認が出て、ログに「終了: コアを止めています」が残り、プロセスは約 15 秒以内に消えた。再起動後、ホームに有効長 30:30 の録音が復旧の候補に出た。途中の観察ドライバー（node）がメモリ不足で止められたが、アプリの録音は続いていた（03:42 時点で壁時計と一致）。ログに `asrInputLost`（約 0.0 秒）が 1 回 |
| AUD-DEVICE-04 | PASS | 81325d4 | Windows 実機・ループバック | `aud04-run.txt` `aud04-before-kill.png` `aud04-home-after-kill.png` `aud04-recovered-opened.png` | 19:17:46 に録音開始、19:19:10 に強制終了。ジャーナルは 83.71 秒、欠落 0。再起動後、ホームに有効長 1:23 の録音が出た。「復旧して開く」で「復旧したプロジェクトを開きました」、編集画面に「音声がありません」は出ず、タイムラインの目盛りは 01:15 まで、帯は 359 px（約 1:30、端の余白を含む）。保存（`aud04-recovered.vdoc`）して文字起こしすると 6 発話、最後は 01:01〜01:02。その発話から再生すると時計が 00:01:01.5→00:01:02.1 と進んだ |
| AUD-DEVICE-05 | PASS | 81325d4 | Windows 実機・ループバック | `aud05-run.txt` `aud05-after-stop.png` `aud05-audio-input-after-stop.png` `ed02-rec.txt` `ed02b-rec.txt` | 約 70 秒録音して停止。停止は 0.28 秒で戻った。ジャーナルは 70.03 秒、欠落 0。タイムラインの末尾の目盛りは 01:10、発話は 00:00〜01:05 の範囲（前回は 03:00 まで伸びていた）。停止後に設定の音声入力を開くと `PC の音: スピーカー (Realtek High Definition Audio)（既定）` が出て「確認中...」にならなかった。ED-DEVICE-02 用の 2 回の録音（96 秒・70 秒）でも、停止は 1.38 秒・1.41 秒で戻り、停止後 7 秒以内に音声入力の表示が出た。ヘッドホン切替・Bluetooth 通話は未実施 |
| WIN-DEVICE-01 | PASS | 81325d4 | Windows 実機 | `w01-mini-open.png` `w01-mini-reopen-main.png` `w01-main-after-mini.png` | 編集画面から開くと「録音 — VDoc Studio」の小窓（中身 380×128）に録音ボタン、`00:00 待機中 マイク`、最新の 1 行、「本体のウィンドウを開く」が出た（前回は白・`about:blank`）。内容のある文書では「録音は新しい文書で始めます」と出て録音しない。新規文書で小窓から録音すると時間が 00:01→00:07 と進み、止めると最新の行が更新された。小窓を閉じ（`WM_CLOSE`）、開き直すと中身が出た。「本体のウィンドウを開く」で主ウィンドウが前に出た |
| WIN-DEVICE-02 | PASS | 81325d4 | Windows 実機・マイク・ループバック | `aud01-titles.txt` `ed02-rec.txt` `aud04-before-kill.png` | タイトルの時間は止まらず、壁時計と 1 秒以内で合った（30 分録音で 19:57:54 に `● 録音中 27:32` ＝ 開始から 1653 秒）。小窓の時間も 76 秒の時点で 01:16。停止後のタイムラインはジャーナルの長さと合う（AUD-DEVICE-01・04・05）。タスクバーの赤い帯・バッチの進み具合は未確認 |
| WIN-DEVICE-04 | PASS | 81325d4 | Windows 実機 | `w04-close-confirm.png` | 保存済みの `w04.vdoc` の先頭発話に `Z` を打つと、ヘッダーが「保存済み」→「未保存」になった。主ウィンドウを閉じると「アプリを終了しますか？ 保存していない変更があります。」（キャンセル・保存せずに終了・保存して終了）が出て、キャンセルで閉じなかった。保存（Ctrl+S）で「保存済み」に戻った。**合わない点:** 是正の依頼にある「元に戻すで保存時の内容に戻すと『保存済み』に戻る」は起きない。元に戻すで本文が保存時と同じになり、元に戻すが押せなくなっても「未保存」のまま。コアは編集の回数（`project.rs` の `edits != saved_edits`）で判定し、元に戻すも 1 回と数えるため。確認が余分に出る側で、変更を失う側ではないので、台帳の判定は PASS にした |
| ED-DEVICE-13 | PASS | 81325d4 | Windows 実機 | `ed13-editor-name-empty.png` `ed13-history-editor.png` | 編集者名が未設定のとき、欄の値は空で、プレースホルダが `管理者`（文字色 rgb(117,117,117)、入力の文字は rgb(30,41,59)）。空にしてフォーカスを外しても空のまま。本文を直して保存し「変更履歴（全体）…」を開くと、19:08・19:09・19:10 の記録の編集者は `管理者`、「記録のつながり: 正常」 |
| ED-DEVICE-02 | PASS | 81325d4 | Windows 実機・Microsoft IME・ループバック | `ed02-final-during-compose.png` `ed02-compose-committed.png` `ed02-final-during-compose-cancel.png` `ed02-compose-cancelled.png` | PC の音の録音中に先頭発話の末尾で `nihongo` を打つと `にほんご` の変換が始まった。変換中に発話が 9→11 に増えても compositionend は出ず、変換中の文字は残った。Enter で `にほんご` は 1 回だけ確定した（全発話で 1 回）。別の録音で `kaigi` を変換中に発話が 1→3 に増え、Esc で `かいぎ` は消え、元の `うん。今月。` と新しい 2 発話は残った |
| DIST-DEVICE-01 | BLOCKED | 81325d4 | — | Release run 50472577569 のログ | Release が失敗し、NSIS ができなかった |
| DIST-DEVICE-04 | BLOCKED | 81325d4 | — | 同上 | Release が失敗し、持ち運び ZIP ができなかった。手元で作った ZIP（上）では `seibunka` の警告は出なかったが、Release の成果物ではないので判定に使わない |

件数: PASS 8、BLOCKED 2。

#### Release が英語モデルの照合で止まる

- 再現: `release.yml` を main（`81325d4`）で手動実行する（run `50472577569`、2026-12-19T09:47Z）
- 期待: 英語モデルの SHA-256 が `asr-source.env` の `EN_MODEL_SHA256` と一致して先へ進む
- 実測: 「Fetch English model」が `英語モデルの SHA-256 が違います: 652181d80dfe0e8e0659cf32036d1d6ef56fa2f1ab5b35c54d0cee8a663e8954` で止まる。この値は `asr-source.env` の `EN_MODEL_SHA256` と同じ。ステップの env 表示に `EN_MODEL_SHA256` の行が無かった
- 見立て: `asr-source.env` はリポジトリでは LF だが、Windows のチェックアウトでは CRLF になる（この PC でも `git ls-files --eol` が `i/lf w/crlf`）。「Read ASR source」の `grep -E '^[A-Z_]+=' tools/package/asr-source.env >> "$GITHUB_ENV"` で値の末尾に `\r` が残り、PowerShell の `-ne` 比較が一致しない。英語モデルの取得は 02f6443（2026-12-19 08:04Z）からで、それより前の Release（run 50421267137、00:52Z）は成功している。対処の案は `.gitattributes` に `tools/package/asr-source.env text eol=lf`、または読み込みで `tr -d '\r'`
- 対象コミット: `81325d4bac95b0ff5c3a271e8959fb158f1757cc`

#### 再試験で気づいたこと（判定は変えない）

- WIN-DEVICE-04: 元に戻すで保存時の本文に戻しても「未保存」のまま（上の表）。是正の依頼の期待と合わない。直すなら保存時の版との比較が要る。
- AUD-DEVICE-04: 発話から再生すると、再生モードが「停止」でも時計が 01:01.5〜01:02.1 の間で巻き戻って繰り返すように見えた（1 秒ごとの観察なので、発話の終わりで止まって再開した可能性もある）。
- 「破棄して続行」で捨てた新規文書の録音（0:07・1:10・1:36・1:10 の 4 本）も、次の起動で復旧の候補に残る。音声を守る側の動きと考えられるが、利用者には「捨てたはずの録音」が出る。

### セッション（2026-12-19 21:46–22:20 JST、bf83387 の Release）

- 対象コミット: `bf8338714e00f9ee7919b1ffc066e06817088644`（文書は `origin/main` の `fcab995` で読んだ。取得時に作業ツリーは clean）
- 成果物: Release run `50482277629`（workflow_dispatch、main、`bf83387`、成功）を `gh run download` で取得。SHA-256 は `SHA256SUMS.txt` とすべて一致
  - NSIS `VDoc Studio_0.1.0_x64-setup.exe` `1f522931eb82d3cb6b2ddc02a417f32b970b4135f3ffd902255a2a7cdfb0fba9`
  - MSI `VDoc Studio_0.1.0_x64_ja-JP.msi` `51d2a62c95deb9c245a7ba35818442b840ed7a2bedf02f22baa3b014876d1173`（ハッシュのみ）
  - 持ち運び ZIP `desktop-asr-0.1.0-windows-x64-portable.zip` `3fa4db032ae129a62797bcdc6b46ff04b54a8ef34ff8ea6ee48c93e1095c7632`（展開した `desktop-asr.exe` は `E4E33B563137B7606A07DE9CA79B4F9D115A518796256E268EB0C3BF67802A8D`）
  - インストールされた `desktop-asr.exe` は `A463091DC99F7A245FABFC110FB28B00A65E45F11E5144F3666AEA131B27C257`
- ビルド: この PC ではしていない
- PC・音声: 前回と同じ PC、Realtek の内蔵マイクとスピーカー。22:06 ごろ USB ヘッドセットがつながれ、OS の既定のマイクが `マイク (2- USB Headset + Microphone)` に変わった。その後の録音は設定で `内蔵マイク (Realtek High Definition Audio)` を選んで行った
- 機能の項目は持ち運び ZIP（`D:\DX\verify-win-retest\zip\…\desktop-asr.exe`）、DIST-DEVICE-01 はインストール版で試した。操作のしかたは前のセッションと同じ（CDP・`WM_CLOSE`・`Stop-Process -Force`・`keybd_event` の実キー・PC の音は `ja_meeting_synth_16k.wav` の繰り返し再生）
- 判定者: Claude Code（CLI、Windows 実機）。製品コードは変更していない
- 証跡: スクリーンショットは `D:\DX\verify-win-retest\shots\`、操作の記録は `D:\DX\verify-win-retest\*.txt`（リポジトリには入れない）

前のセッションの表は書き換えていない。

| 試験 ID | 結果 | 対象コミット | 環境 | 証跡 | 備考 |
|---|---|---|---|---|---|
| DIST-DEVICE-01 | PASS | bf83387（NSIS） | Windows 実機・インストール版 | `dist01-installed-launch.png` | `/S` でユーザー単位にインストール（終了コード 0、約 1 分 30 秒）。`%LOCALAPPDATA%\VDoc Studio` に `desktop-asr.exe`・`asr\`・`licenses\`・`uninstall.exe`。`asr\models\seibunka\kana_kanji.tsv` あり。起動ログは `ASR: ライブラリ 0.20.0 … モデル …\VDoc Studio\asr` で、`seibunka_unavailable` は出ない。データは従来の `%LOCALAPPDATA%\app.desktop-asr.desktop` を使い、前の版の復旧の候補が出た。旧「Desktop ASR」（前回 DIST-DEVICE-02 で入れたもの）は消えず、アプリの一覧に「Desktop ASR」と「VDoc Studio」の 2 つが残る（下の備考）。SmartScreen は前回と同じく未確認 |
| DIST-DEVICE-04 | PASS | bf83387（ZIP） | Windows 実機・持ち運び版 | `D:\DX\verify-win-retest\aud05-run.txt` | 展開して起動すると「持ち運び版: データは …\data」、`seibunka` の警告なし。`asr\models\seibunka\kana_kanji.tsv` と `asr\licenses\mozc_dictionary_oss.NOTICE.txt` あり。設定の「正文化（ケバ取り・整文）の既定」はオンで操作でき、「使えません」の表示はない。PC の音を認識したあともログに正文化の警告は出ない |
| WIN-DEVICE-04 | PASS | bf83387 | Windows 実機 | `w04-after-undo.png` `w04-close-confirm.png` | 保存済みの `w04c.vdoc` に `Z` を打つと「未保存」、元に戻すで本文が保存時に戻ると「保存済み」に戻った（前回の指摘が直った）。やり直しで「未保存」、閉じると確認（キャンセル・保存せずに終了・保存して終了）、キャンセルで閉じない。元に戻して「保存済み」で閉じると確認なしで終了し、ファイルのハッシュは元のまま |
| ED-DEVICE-13 | PASS | bf83387 | Windows 実機 | `ed13-editor-name-empty.png` `ed13-history-editor.png` | 未設定で欄は空、プレースホルダ `管理者`（rgb(117,117,117)）。空にして外しても空。本文を直して保存すると 21:52:19 の履歴の編集者は `管理者`、「記録のつながり: 正常」 |
| WIN-DEVICE-01 | PASS | bf83387 | Windows 実機 | `w01-mini-reopened.png` | 小窓に録音ボタン・`00:00 待機中 マイク`・最新の 1 行。新規文書で録音すると 00:01→00:07、止めると最新の行が更新。閉じて開き直しても中身が出て、「本体のウィンドウを開く」が効いた |
| AUD-DEVICE-05 | PASS | bf83387 | Windows 実機・ループバック | `aud05-after-stop.png` `aud05-audio-input.png` | 約 70 秒で停止、1.26 秒で戻った。ジャーナル 71.06 秒・48 kHz・欠落 0。タイムラインの末尾は 01:11。停止後に音声入力を開くと PC の音のデバイスが出て「確認中...」にならない（今回は道具の都合で停止の約 30 秒後に開いた。ED-DEVICE-02 用の録音の停止も 1.28 秒・1.49 秒で戻った） |
| ED-DEVICE-02 | PASS | bf83387 | Windows 実機・Microsoft IME・ループバック | `ed02-final-during-compose.png` `ed02-compose-committed.png` `ed02-final-during-compose-cancel.png` `ed02-compose-cancelled.png` | `にほんご` の変換中に発話が 1→3 に増えても compositionend は出ず、Enter で 1 回だけ確定。`かいぎ` の変換中に 6→7 に増え、Esc で `かいぎ` は消え、`にほんご` と新しい発話は残った。1 回目の試行はミニウィンドウを開いたままで、本文に IME の入力が届かなかった（下の備考） |
| AUD-DEVICE-04 | PASS | bf83387 | Windows 実機・ループバック | `aud04-home-after-kill.png` `aud04-recovered-opened.png` `D:\DX\verify-win-retest\aud04-playback.txt` | 22:01:17 に録音開始、22:02:39 に強制終了（タイトル `● 録音中 01:22`）。ジャーナル 82.07 秒・欠落 0。再起動後に有効長 1:22 の候補、復旧して開くと「音声がありません」なし、帯 352 px（約 82 秒＋端の余白）。保存して文字起こしすると 7 発話、最後は 01:13〜01:16。**巻き戻るように見えた点:** Alt+P（キャレット位置から再生）は再生モードを「セグメントループ」に切り替える仕様で、時計は 01:13.4→01:16.0 を繰り返し、モードの表示も「セグメントループ」になる。止めて（01:15.756）再開すると約 01:13.76 から再生した。聞き直し支援の「再開で戻す秒数」は既定の 2 秒（設定は未変更、`uiPrefs.ts` の既定）で、その分だけ戻っている。不具合ではない |
| AUD-DEVICE-01 | PASS（5 分） | bf83387 | Windows 実機・内蔵マイク | `D:\DX\verify-win-retest\aud01b-rec.txt` `aud01-recovery-candidate.png` | 依頼どおり 5 分。22:13:05 開始、22:18:06 に停止、1.14 秒で戻り、8 秒を超えないので「停止を待っています」は出ない。ジャーナル 300.94 秒・48 kHz・欠落 0。タイムラインは 05:00 まで、16 発話。停止後すぐ音声入力の表示が出た。保存せずに終了すると確認が出て、ログに「終了: コアを止めています」、プロセスは約 25〜30 秒で消えた（前回の 30 分録音のあとは 15 秒以内）。再起動後に有効長 5:00 の候補が出た。1 回目（22:04:58 開始）は録音中に USB ヘッドセットがつながれて止まったので数えていない（下の備考） |
| WIN-DEVICE-02 | PASS | bf83387 | Windows 実機・マイク・ループバック | `aud01b-rec.txt` | タイトルの時間は壁時計と 1 秒以内（57.0 秒で 00:56、67.9 秒で 01:07、強制終了の直前は 01:22）。停止後のタイムラインはジャーナルの長さと合う |

件数: PASS 10。

#### 再試験で気づいたこと（要確認。判定は変えない）

- **録音中に既定のマイクが変わると録音が止まる（AUD-DEVICE-02 の範囲）。** 22:04:58 にマイク（OS の既定）で録音を始め、22:06:39 に USB ヘッドセットがつながれて OS の既定が変わると、`recordingDeviceLost: 録音デバイスを使えなくなりました: The stream configuration is no longer valid and must be rebuilt.。それまでに取得した音声は保持しています。` が出て録音が止まった。続けて再生も `playbackFailed`（再生デバイスを使えなくなりました）。その後の操作は人が行い、その録音は「破棄して続行」で捨てたと聞いている。そのため、この録音のジャーナル（約 101 秒）が残っていないことは不具合とはしない。ほかの捨てた録音のジャーナルは残っていたので、捨てたときに消えるかどうかの扱いが揃っているかは確かめたほうがよい。設定でマイクを「OS の既定」にしているときに既定が変わったら新しい既定へ切り替えて続けるかは、仕様として決める必要がある。
- **ミニウィンドウを開いたままだと、主ウィンドウの本文に IME の入力が届かなかった。** 主ウィンドウを前に出し（SetForegroundWindow）、本文をクリックしてから `keybd_event` で打っても、変換も文字も入らなかった。ミニウィンドウを閉じると同じ操作で変換が始まった。常に手前のミニウィンドウがキーボードのフォーカスを持ったままになる可能性がある。人の手で、ミニウィンドウを開いたまま主ウィンドウの本文に打てるかを確かめる。
- **設定のパネルを開いたまま主ウィンドウを閉じる要求を送ると、確認も出ず閉じもしなかった。** パネルを閉じてから送ると確認が出た。× ボタンで同じになるかは未確認。
- **改名で上書きインストールにならない。** 「VDoc Studio」の NSIS は `%LOCALAPPDATA%\VDoc Studio` に入り、旧「Desktop ASR」（`%LOCALAPPDATA%\Desktop ASR`）は残る。データのフォルダ（`app.desktop-asr.desktop`）は共通なので設定・復旧の候補は引き継がれる。単一起動も共通なので、旧版と新版を同時には起動できない。DIST-DEVICE-02（上書きインストール）を新しい名前で試し直し、旧版を消す案内が要るか決める。

### セッション（2026-12-23 未明 JST、b4fcfe1 の Release）

- 対象コミット: `b4fcfe122d0d3729186a42c14af1d43c72370c8c`（PR 156 のブランチ。アプリ本体のコードは main の `10d0179` と同じで、違いは同梱物の検査だけ）
- 成果物: Release run `51106912426`（workflow_dispatch、成功）。3 ファイルの SHA-256 は `SHA256SUMS.txt` とすべて一致。署名なし
  - NSIS `56B39FDC…`、MSI `40BE3F65…`（どちらもハッシュのみ。インストールはしていない）
  - 持ち運び ZIP `F698DC78ECE38A8B6256CFBAF51EE2E4794E4A9921ECB04273CAD17403D4EE11`（`desktop-asr.exe` は `52E63B998F5E84897776BD0B6031B832CEAA2A90099CCDCEDDE94D410FCCDF38`）
- PC・音声: これまでと同じ PC（Windows 10 LTSC 1809、i5-10310U、8 GB）、Realtek の内蔵マイクとスピーカー
- 操作のしかた: CDP・`WM_CLOSE`・強制終了。PC の音は `ja_meeting_synth_16k.wav` の再生。判定者は Claude Code
- 証跡: `D:\DX\desktop-asr-app\target\device-test-1222\` の `logs\` と `shots\`（リポジトリには入れない）

| 試験 ID | 結果 | 対象コミット | 環境 | 証跡 | 備考 |
|---|---|---|---|---|---|
| DIST-DEVICE-04 | PASS | b4fcfe1（ZIP） | Windows 実機・持ち運び版 | `logs\` | 初回の起動は約 33 秒、2 回目からは 2.4〜5 秒。データは ZIP の `data\` に入る |
| AUD-DEVICE-05 | PASS | b4fcfe1 | Windows 実機・ループバック | `05c.txt` `05c-stopped.png` | 32.4 秒を録音し、途中の一時停止 5 秒の間は 00:15 のまま。試験音が入り（全体 −33.3 dBFS）、発話 2 件 |
| AUD-DEVICE-04 | PASS | b4fcfe1 | Windows 実機・内蔵マイク | `07b.txt` `07b-recovered.png` | 録音中に強制終了。有効長 0:29 の候補から音声が戻り、保存できた。文字起こしは別の候補「編集を戻す」に残り、音声とは別の文書になる（下の備考） |
| K-01・K-06 | PASS | b4fcfe1 | Windows 実機・内蔵ドライブ | `logs\` | 強制終了しても元の `.vdoc` は変わらず、編集は「編集を戻す」で戻る。「後で」を選んだ記録は次の起動でも出る |
| S-02 | PASS | b4fcfe1 | Windows 実機・内蔵ドライブ | `04.txt` | 読み取り専用では権限の案内が出て、解除すると保存できた |
| S-04 | FAIL | b4fcfe1 | Windows 実機・内蔵ドライブ | `13a2-locked.txt` `13-locked.png` | 元のファイルは変わらず、放した後は保存できた。ただし案内が「使用中」でなく「権限なし」だった。5c7664c で是正 |

2026-12-23 の点検での追記（同じ成果物。上の表に書いていなかった結果を、実機のログ `logs\` から足した）:

| 確かめたこと | 結果 | 証跡 | 備考 |
|---|---|---|---|
| 日本語・空白入りのパスから取り込み → 文字起こし → 編集 → 保存 | PASS | `01c.txt` | 発話は 1 件 |
| 元に戻す、二重起動 | PASS | `02.txt` | 2 つ目は終了コード 0 で終わり、アプリは 1 個のまま |
| 設定のパネルを開いたまま閉じる | PASS | `02.txt` | 終了の確認が最前面に出て、キャンセルで閉じない |
| 保存して終了（保存先あり） | PASS | `02.txt` `03.txt` | 1.3 秒で終了。`.vdoc` が更新され、`.lock` は残らず、開き直すと編集が残っていた |
| 未保存なしで閉じる | PASS | `08a.txt` | — |
| 再生・一時停止・再開 | PASS | `06.txt` `06c.txt` | — |
| 発話のループ | NOT RUN | `06c.txt` | 位置を 1 回測っただけで、繰り返しは確かめていない |
| 保存せずに終了 | NOT RUN | — | ログが無い（`81325d4`・`bf83387` では終了まで確認） |

#### 見つけた不具合（PR 156 で是正）

- 起動直後、ホームの「マイク」「PC の音」が押せないことがある。「一覧を更新」で直る。デバイスの一覧が、画面の購読より先に求められると届かなかった（6d73860）。
- 「停止（位置を戻す）」や、止まっているときの「3 秒進む」で、時刻の表示が動かない（6d73860・101d1b1）。
- 使用中のファイルへの保存の失敗を「権限なし」と案内する（S-04、5c7664c）。

#### 気づいたこと（判定は変えない）

- 録音中の強制終了の後、音声は「復旧して開く」、文字起こしは「編集を戻す」で別々の文書に戻る。一覧では同じ回のものと分からない。先に編集を戻した場合は試していない。
- 最初の文字起こし（文書全体）を途中で止めるボタンが無かった。依頼を受けて停止と再開を付けた（契約 v0.42.0）。89b7e03 の実機で確認した（下のセッション）。
- 認識済みの文書で「文字起こし」を押すと、認識済みという理由と一緒に「録音・認識中、または読み取り専用のため」とも出る。
- 保存の失敗の通知は、保存し直して成功しても残る。通知は状態欄に重なる。

### セッション（2026-12-23 03:20–03:25 JST、5c7664c の Release）

是正 3 件の再試験。主要な操作の回帰も短く確かめた。

- 対象コミット: `5c7664c683eecd55bcf75942c8f414da06247226`（PR 156 のブランチ）
- 成果物: Release run `51126234694`（workflow_dispatch、成功）。3 ファイルの SHA-256 は `SHA256SUMS.txt` とすべて一致。署名なし
  - NSIS `303778da56e6a55c3449353b83d8fb99ab2339ac17e39a465180974c3e853acd`、MSI `9217f86cb4b5adabd3a9fb1c1228a1bcaf9428241aaac99ed501b5c813e4d540`（どちらもハッシュのみ）
  - 持ち運び ZIP `8723a9f1cb4ba540bce1936bb3f81a573834a16f2af1847411fb1efa44390a34`（`desktop-asr.exe` は `ef7423d0e5e47e4dc42eb4cd745396eda4cdcd17edbd3caae6da1e97052fa759`）
- PC・操作のしかた・証跡の場所は上のセッションと同じ（ログの名前の末尾は `-v2`）

| 試験 ID | 結果 | 対象コミット | 環境 | 証跡 | 備考 |
|---|---|---|---|---|---|
| 起動直後の録音元 | PASS | 5c7664c | Windows 実機・持ち運び版 | `11-devices-v2.txt` | 7 回の起動すべてで、「一覧を更新」を押さずに「マイク」「PC の音」が有効 |
| 停止・頭出しの表示 | PASS | 5c7664c | Windows 実機 | `12-stop-seek-v2.txt` `12-stopped.png` | 停止で 7.366 → 1.916 秒（次に鳴らし始める、カーソルのある発話の先頭）。停止中の「3 秒進む」で 4.916 秒 |
| S-04 | PASS | 5c7664c | Windows 実機・内蔵ドライブ | `21c2-locked-v2.txt` `21-locked-v2.png` | 「保存に失敗しました（使用中）」。元のファイルは変わらず、放した後は保存できた |
| S-02 | PASS | 5c7664c | Windows 実機・内蔵ドライブ | `22-regress-v2.txt` `22-readonly-v2.png` | 案内は「権限なし」のまま。解除後に保存できた |
| AUD-DEVICE-05 | PASS（約 11 秒） | 5c7664c | Windows 実機・ループバック | `24-loop-v2.txt` | 10.92 秒、全体 −32.2 dBFS、発話 3 件 |
| DIST-DEVICE-04 | PASS | 5c7664c（ZIP） | Windows 実機・持ち運び版 | `11-devices-v2.txt` | 展開後の初回の起動は 4.7 秒 |

気づいたこと: 認識に渡せなかった音声が 0.0 秒でも、「取りこぼしました」「認識し直しました」「再認識が終わりました（0 件）」の通知が続けて出る。ループバックの録音の 3 件のうち「あっ。」「あ。」は、前の版の録音では出ていない（1 回だけなので退行かは不明）。

### セッション（2026-12-23 05:08–05:11 JST、89b7e03 の Release）

最初の文字起こしの停止と再開（契約 v0.42.0）の実機試験。6 項目すべて合格。

- 対象コミット: `89b7e03c608176c0538db7540827ffc6429b720e`（PR 156 のブランチ）
- 成果物: Release run `51148710836`。3 ファイルの SHA-256 は `SHA256SUMS.txt` と一致。使ったのは持ち運び ZIP `b530024b7d578b3402effd3b54582bf06c7b05a19037e59858bdfc4238f5744a`
- PC・操作のしかたは上のセッションと同じ。音声は `ja_meeting_synth_16k.wav` を 20 回つないだ 578 秒。証跡は `logs\run-v3.txt`・`logs\stop-v3.txt`・`shots\v3-*.png`

| 確かめたこと | 結果 |
|---|---|
| 文字起こし中に停止ボタンが出て押せる | PASS |
| 発話 2 件で停止。押してからボタンが戻るまで 3.0 秒、通知が出て本文 2 件が残る | PASS |
| 閉じて開き直しても本文が残り、「続きから文字起こし」になる。中断の帯は出ない | PASS |
| 続きから最後まで認識（計 52 件）。停止前の本文は変わらず、続きは停止位置より後で、時刻の重なりなし | PASS |
| 開始の 0.03 秒後に停止しても 2.2 秒で止まり、もう一度押すと最初から始まる | PASS |

気づいたこと: 開き直すと警告「前回の文字起こしに関する保全データを検出しました（所有情報がない候補: 1 件）」（`asrRecoveryReviewRequired`）が出た。
認識ジャーナルは `asr/events/` に書くのに、検査（`inspect_startup_asr_recovery`）と復旧（`recover_asr_journal`）は `asr/` の直下だけを探すため、見つからない。
main にもある不具合で、停止とは関係ない。文字起こし済みの文書を開くたびに警告が出て、認識中に落ちた記録の復旧候補も見つからなかった。画面も、落ちた直後の候補（`active`）を出していなかった。
どちらも是正し、落ちた瞬間のファイルから本文を戻す試験を足した（`fault_injection.rs`）。実機の結果は次のセッション。

### セッション（2026-12-23 06:44–06:45 JST、0a1b651 の Release）

文字起こし中に落ちた後の復旧（PR 157）の実機試験。復旧の実行が FAIL。

- 対象コミット: `0a1b6512ae4f353bd083dc1298df2a9520703629`（PR 157 のブランチ）
- 成果物: Release run `51168336294`。3 ファイルの SHA-256 は `SHA256SUMS.txt` と一致。使ったのは持ち運び ZIP `c9505020434ebd3e8435eddfb5a99ba41667e93a69f114683ab4be707c0614fd`
- PC・音声・操作のしかたは上のセッションと同じ。証跡は `logs\run-v4.txt`・`logs\recover-v4.txt`・`shots\v4-*.png`

| 確かめたこと | 結果 |
|---|---|
| 発話 5 件が出た所で強制終了。文書は開け、認識の記録が残る | PASS |
| 開き直すと「前回中断した認識があります」と「復旧する」が出て押せる | PASS |
| 「復旧を開始」で本文が戻る | **FAIL**。4 件目まで戻した所で止まり、「previous speaker mapping」の失敗の通知。元の記録は残る |
| 復旧した文書を開き直しても帯・警告が出ない | NOT RUN（上の失敗のため） |
| 文字起こし済みの文書（52 件）を開いても帯・警告が出ない | PASS |

原因: 名前の無い話者 ID は、文書に話者が 1 人でもいると新しい話者として扱わず、復旧を止めていた。2 人目の話者（`spk_1`）が出る文字起こしは必ず止まる。それまでの試験は話者が 1 人だった。
同じ理由で、認識の途中で保存した後に落ちた場合も止まる（話者と正文化の相手の対応がメモリにしか無い）。
6399644 で是正した。最初から反映するときは認識中と同じく新しい話者を作り、途中で保存した場合は反映済みの記録と本文の時刻から対応を戻す。複数の話者と途中保存の試験を足した。実機の再試験は次のセッションで PASS。

### セッション（2026-12-23 07:51–07:53 JST、6399644 の Release）

上の FAIL の再試験。途中で保存した後に落ちた場合も加えた 7 項目すべて合格。

- 対象コミット: `6399644aa47572fb60e2c04cdafbbed241afcea1`（PR 157 のブランチ）
- 成果物: Release run `51183030370`。3 ファイルの SHA-256 は `SHA256SUMS.txt` と一致。使ったのは持ち運び ZIP `4d54569faef591d4c3c1bf3cf2113d97b89cefc5f958975245eb69b290875f9f`
- PC・音声・操作のしかたは上のセッションと同じ。証跡は `logs\run-v5.txt`・`logs\recover-v5.txt`・`shots\v5-*.png`

| 確かめたこと | 結果 |
|---|---|
| 話者 2 人・発話 5 件が出た所で強制終了し、開き直して復旧。5 件すべてが話者 2 人で戻り、欠け・重複なし | PASS |
| 発話 3 件で保存し、7 件まで進んだ所で強制終了して復旧。7 件すべてが話者 2 人で戻り、欠け・重複なし | PASS |
| どちらも、復旧した文書を開き直すと本文は同じで、帯・警告が出ない | PASS |
| 文字起こし済みの文書（52 件）を開いても帯・警告が出ない | PASS |

気づいたこと（判定は変えない）:

- 復旧して保存した後も、起動直後の「残った録音・未保存の編集があります」に、同じ文書の「未保存の編集」が残る。落ちる前の編集ジャーナルで、「削除」で消せる。
- 復旧した後のボタンは「文字起こし」のままで、「続きから文字起こし」にならない。続きから始められるのは自分で停止したときだけなので、落ちた後の残りの音声は文字起こしできない（コードで確認。実機では押していない）。e52d49e で対応し、次のセッションで PASS。

### セッション（2026-12-23 09:02–09:04 JST、e52d49e の Release）

PR 157 で足した「復旧した後の残りの音声を続きから文字起こしする」の実機試験。

- 対象コミット: `e52d49e23bade9b86ce552e96fc3a437cff00097`（PR 157 のブランチ）
- Release run 51196219132 の持ち運び ZIP。SHA-256 は `343B0B5A394B4448BE5D07208A018C757B3F62CF60F443862CB3F72A85C1A512` で、取得後に照合して一致
- 音声: 日本語の合成会議音声を 20 回つないだ 578 秒の WAV

| 項目 | 結果 |
|---|---|
| 認識中に強制終了し、開き直すと「復旧する」が出る | PASS |
| 復旧すると、落ちる前に見えていた 5 件（話者 2 人）が欠けも重複もなく戻る。通知に「続きから文字起こし」の案内が出る | PASS |
| 閉じて開き直しても本文が残り、中断の帯も警告も出ない | PASS |
| ボタンが「続きから文字起こし」になり、最後まで認識（計 47 件）。復旧した本文は変わらず、続きは復旧した終わり（44.1 秒）より後で、時刻の重なりも ID の重複もなし | PASS |
| 終わると保存済みになり、ボタンは「文字起こし」に戻る。開き直しても本文が同じで、中断の帯も警告も出ない | PASS |

気づいたこと:

- 続きの発話は新しい話者（話者 3・4）になる。自分で停止して続きから始めたときと同じ仕様で、前の話者とは自動で結び付けない。
- 最後の発話は 559.6 秒で終わり、残りの約 18 秒に発話はない。89b7e03 の試験では 569.9 秒から「よいしょ。」があった。認識のばらつきか取りこぼしかは、この試験では切り分けていない。
  → 2026-12-23 に Linux で切り分け済み。取りこぼしではない。同じ版の認識エンジンに同じ音声を通しで渡しても最後の発話は 559.6 秒で終わり、残りは 577.5 秒まで認識にかけたうえで、自信が低く採用されていない。この音声は言葉ではない合成音なので、文字の有無を末尾の判定に使わない。
- 起動直後の「残った録音・未保存の編集があります」には、復旧した後も同じ文書が残る（6399644 と同じ）。

### セッション（2026-12-23 13:10–23:11 JST、PR 159・160 と PR 162 の Release）

出荷前に残る項目のうち、画面操作のスクリプトで試せるものを実機で実行した。見つけた不具合は PR 162 で直し、直した版でもう一度試した。ビルドの呼び名（v7・v10・v11・v13・v14）と SHA-256 は `acceptance-ledger.md`「試験したビルド」。

- 音声: Windows の読み上げ（男女 3 人の声）で作った日本語の会話。文と時刻の正解があり、文字と時刻の判定に使った。録音は PC の音だけで行い、マイクは使っていない。

| 項目 | 結果 | 版 |
|---|---|---|
| R-03 録音の停止直後の強制終了（3 通り）、K-02・04・05・08、R-02（3 通り） | PASS | v7（R-02a は v11 でも） |
| K-03 1 時間の文書（約 118 MB）の保存中の強制終了（5 通り） | PASS。文書は保存前の内容で開け、編集は記録から戻る | v10 |
| 録音中の × → 取り消し・保存先を選ばない・保存して終了・保存せずに終了、ミニウィンドウを開いたままの × | PASS | v7・v11・v13 |
| 一括処理中の × → 続きから再開（6 件）、10 件を続けて処理、最小化 | PASS | v7 |
| 末尾の文字、止めて続ける（ASR-DEVICE-03） | PASS | v13 |
| キー操作一式、発話をまたぐ編集（ED-DEVICE-03・04） | PASS | v13 |
| 書き出し 7 形式（ED-DEVICE-14）。Word・Excel でも開いた | PASS | v7・v10 |
| 声紋の登録・再起動・識別・バックアップと復元の 2 通り（ASR-DEVICE-01） | PASS | v11 |
| 1 時間の音声の文字起こし（L-02 の一部） | PASS。602 秒で終わり、360 発話すべてに文字がある。画面の応答は最大 0.4 秒 | v7・v10 |
| 動画（mp4・mov・mkv）、プロジェクト情報、倍速、発話・A-B ループ、辞書、設定（ED-DEVICE-15） | PASS | v13 |
| 英語モデル、左右の声を別の話者にする（ASR-DEVICE-02） | PASS | v7 |
| 開閉 30 回（L-03） | PASS。メモリとスレッドは増え続けない | v7 |
| 書き込みを拒否したフォルダ（S-03） | PASS | v13 |
| 長い題名、1 時間の文書の末尾の編集、キーボードだけの操作 | PASS | v10 |

3 時間 15 分の試験（48 kHz・ステレオ、4.2 GB）:

| 項目 | 結果 | 版 |
|---|---|---|
| 録音中にミニウィンドウを開閉し、195 分で停止 → 保存（190 秒）→ 開き直し（84 秒）→ 先頭・3 時間 6 分・末尾を再生 | PASS。停止は 1.2 秒。本体のメモリは 555 → 691 MB、画面を含む全体は 725 → 3,193 MB。開き直すと全体で 600 MB | v13 |
| 同じ音声の文字起こし | FAIL。2,597 発話が出たが、保存が「保存したファイルを検証できません」で失敗。元の文書と編集中の内容は残る | v13 |
| 同じ音声の文字起こし（直した版） | PASS。認識は約 41 分、2,597 発話。文字の無い 1 分は無い。保存まで成功 | v14 |
| その文書を開き直し、編集して続けて 2 回保存 | PASS | v14 |
| 上の試験で直した所に関わる ASR-DEVICE-03・ED-DEVICE-03・04 | PASS | v14 |

文字起こし後（不要なメモリの片付け後）の画面の JS のメモリは、v13 の 280 MB から v14 の 22 MB に減った。全体は 2,271 MB から 1,844 MB。文書を開いただけのとき（600 MB）より多く、残りの内訳は調べていない。

直した不具合（PR 162）:

1. 止めた文字起こしを続けると、時刻がずれて末尾が抜ける
2. 発話をまたぐ選択に続けて打つと、前の発話の本文が消える
3. 「まとめて作成」の保存先の選び直しで、文書の保存先を選ぶ画面が開く
4. mkv・webm の動画を取り込めない。m4a・mp4 を終わりまで読んだ後に戻れない
5. 録音の始めの音声が認識に渡らず、録音のたびに知らせと再認識が出る
6. 「保存して終了」で、最後の文字起こしが文書に入らない
7. パスフレーズ付きの声紋バックアップを画面から戻せない
8. Enter で確定する前の入力が、画面の移動で消える
9. 確定前の入力があるときの「元に戻す」で、同じ文が重複して見える
10. 4 GB を超える文書は、2 回目以降の保存がすべて失敗する

直していない点:

- 書き出し先のファイルを別のアプリが使っていると「書き出せませんでした」とだけ出て、理由が分からない（元のファイルは無事）。
- 同じフォルダの複数の文書で保存中に落ちると、残った一時ファイルが別の文書の名前で一覧に出ることがある。回収しても別名の新しい文書になるので、元の文書は変わらない。
- 復旧した編集を保存する前にもう一度落ちると、同じ文書の項目が 2 つ並ぶ。
- avi と、音声が Opus の webm は対応していない（取り込みの画面に理由が出る）。

### セッション（2026-12-24 00:22–07:26 JST、main `607289e` の Release）

録音を圧縮して保存する変更（PR 163）が入った main の Release（v15）で、自動で試せる項目を一巡した。音声と進め方は前のセッションと同じで、マイクは使っていない。

| 項目 | 結果 |
|---|---|
| R-02・03、K-02〜05・08、録音中・一括処理中の × | PASS |
| ASR-DEVICE-01〜03、ED-DEVICE-03・04・14・15 | PASS |
| 一括処理、開閉 30 回（L-03）、S-03、1 時間の文字起こし（593 秒） | PASS |
| 長い題名・キーボードだけの操作（UI-DEVICE-03・04） | PASS（1 回目は試験側の手順の誤りで判定できず、直して再試験） |
| 途中が壊れた ogg・m4a・mp3 の取り込みと知らせ、途中で切れた mp3（PR 161） | PASS（一括処理は上と同じ理由で再試験） |
| 60 秒の録音を FLAC で保存 | PASS。保存の前後で長さが同じ、音の差は最大 1/2^16。書き出しは 16 kHz。編集して保存しても音声は変わらない |
| 最大音量の録音（正弦波と矩形波） | PASS。FLAC で入り、差は最大 1/2^15 |
| 前の版で録音した文書（WAV） | PASS。再生・編集・保存でき、音声は元の WAV のまま |
| バックアップを 3 世代作り、古い世代へ戻す | PASS。音声のファイルは 1 つのままで、世代ごとの追加は約 15 KB。戻した文書の音は同じで、置き換える前の文書も残る |
| 前の版（v14）で作ったバックアップ | PASS。一覧に出て復元でき、自動バックアップのときに新しい形へ 1 つずつ置き換わる。置き換えた後も戻せる |
| 3 時間 15 分の録音 → 保存 → 開き直し → 文字起こし | PASS。文書は 98 MB、停止は 0.7 秒、保存は 57 秒、文字起こしは約 39 分。メモリは本体が 509 → 718 MB、全体が 723 → 1,985 MB |
| 4.2 GB の WAV の取り込み → 文字起こし → 開き直して 2 回保存 | PASS。文字起こしは約 46 分、2,597 発話 |

直した不具合: ホーム画面で「開く」「復元する」などを断られたとき、理由がどこにも出なかった。編集画面の外では知らせとして出すようにした（v15 より後の修正で、実機では未確認）。

直していない点: 右下の知らせが、閉じるまで下にあるボタンに重なる。バックアップの一覧では「復元する」や「今すぐ作成」が隠れることがある。知らせを閉じれば押せる。

### セッション（2026-12-24 08:17–09:02 JST、main `1c8042d` の Release の持ち運び版）

PR 164 を含む main の Release（v16）の持ち運び ZIP で、直した所と持ち運び版に固有の動きを確かめた。

| 項目 | 結果 |
|---|---|
| 60 秒の録音 → FLAC で保存 → 開き直し → 再生 → 書き出し | PASS |
| バックアップを 3 世代作り、古い世代へ戻す | PASS |
| 途中で切れた `.vdoc` をホームから開く | PASS。開けない理由がホームに出る（PR 164） |
| 壊れたバックアップをホームから復元する | PASS。復元できない理由が出て、元の文書は変わらない（PR 164） |
| 使った後のフォルダーを、日本語と空白を含む別の場所へ写して使う | PASS。最近開いた文書とバックアップの間隔が引き継がれ、取り込みと文字起こしができる。元のフォルダーは変わらない |
| 利用者フォルダー（`%APPDATA%`・`%LOCALAPPDATA%` の `app.desktop-asr.desktop`）に書かない | PASS。ファイルの数と更新時刻が変わらない |
| 一括処理の完了の知らせ（NOTIF-001） | PASS。アプリの中の知らせと、Windows の通知の一覧に出る |

- 通知は、インストールしたことの無い PC と同じように差出人の登録が無い場合でも、Windows の一覧までは届いた（試験用の通知で確認）。この PC には旧名「Desktop ASR」の登録が残っている。
- 画面の右下への表示は判定できていない。同じときに PowerShell から出した通知も右下に出なかったので、アプリではなく PC の側で表示が止まっているとみられる（集中モードなど。設定は見ていない）。
- 直していない点: バックアップの間隔は 10〜60 分の 10 分単位だが、設定の説明には「10 分以上」とだけ書いてある。15 分などを入れると元の値に戻る。

### セッション（2026-12-24 13:50–18:23 JST、PR 166〜169 の Release）

多チャンネル認識の改修（PR 166）と音声認識ライブラリの更新（PR 167）を出荷に含めるため、認識まわりをやり直した。v18 で不具合が 2 件見つかり、直した版（v19）で確かめた。録音はコンピューターの音だけで行い、マイクは使っていない。

| 項目 | v17 | v18 | v19 |
|---|---|---|---|
| 2・4 チャンネルの重なる発話（11 件・13 件）が残り、元に戻す・やり直す・保存ができる | PASS | PASS | PASS |
| 話者の自動修正が 1 回で戻る（取り込み・録音） | PASS | PASS | PASS |
| 認識中・録音中の強制終了からの復旧 | PASS | PASS | PASS |
| 短い範囲の再認識 → 保存 → 元に戻す → 続けて別の音声 | 未実施 | FAIL | PASS |
| 日本語と空白を含むフォルダーに置いた持ち運び版の文字起こし | 未実施 | FAIL | PASS（話者つき） |
| 停止と再開・キー操作・またぐ編集・書き出し・声紋 | PASS | PASS | PASS |
| 一括処理 | PASS（下の注） | PASS（下の注） | PASS |
| 強制終了・復旧・終了の確認、FLAC・バックアップ、壊れた音声、1 時間の音声 | PASS | PASS | 未実施 |
| 4.2 GB の WAV の取り込み → 文字起こし → 開き直して 2 回保存 | PASS | PASS | 未実施 |

v18 と v19 の差は、ライブラリが sherpa-onnx に渡すパスの判定と、保存状態の知らせだけなので、最後の 2 行は v18 の結果で足りるとした。

直した不具合:

- 日本語名のフォルダーに置くと音声認識を使えない（「Failed to create Silero VAD」）。更新したライブラリが sherpa-onnx 1.x には ANSI のパスを渡していたが、同梱の 1.13.8 は UTF-8 のパスを開く。1.13.4 以降へは UTF-8 で渡すようにした（PR 168）。
- 保存済みの文書を再認識しても見出しが「保存済み」のままで、確認なしに閉じる。結果を反映した後に保存状態を知らせるようにした（PR 169）。以前からあった不具合。

速さ（試験の所要秒。前の版 → 新しい版）: 10 発話の認識 18.2（v17）→ 18.3（v19）、1 時間の音声 573（v17）→ 570（v18）、4.2 GB の WAV 2,510（v17）→ 2,427（v18）。

注:

- 一括処理は v17・v18 で「終了の前に 1 件終わっている」の判定だけ不合格になった。一覧に残っていた別の試験の行を数えた台本の誤りで、6 件が残ることと、やり直して全部終わることは確認できている。
- v19 の録音の試験は 1 回目が不合格だった。残りの認識が終わる前に画面を見比べた台本の誤りで、待つように直して 3 回とも PASS。
- 仕様として残る点: 再認識は対象と前後の範囲をまとめて入れ替え、話者は未割当になる（ADR-0002 I-13）。

### セッション（2026-12-24 19:18–12-25 00:41 JST、v19 の長時間と PR 171 の Release）

**v19 の 3 時間 15 分の録音**（コンピューターの音）: PASS。停止は 0.7 秒、保存は 56 秒、文書は 98 MB。開き直して先頭・3 時間 6 分・末尾を再生できる。書き出した音声の文字起こしは 2,091 秒で、文字の無い 1 分は無い。録音中のメモリは全体で最大 1,975 MB（v15 は 1,985 MB）。

**v20（PR 171、`bc27241`）**: 音声認識ライブラリを `47653a6` へ更新した版。日本語名のフォルダー、取り込み、録音、停止と再開、重なる発話（11 件・13 件）、再認識、強制終了からの復旧、終了の確認、一括処理、英語、声紋、キー操作、書き出しがすべて PASS。

同じ音声・同じ台本での v19 → v20 の比較:

| 音声 | 話者識別 | 時間（秒） | CPU（秒） | アプリ本体の最大メモリ（専用、MB） | 文字の誤り率 |
|---|---|---|---|---|---|
| 10 発話（3 回の平均） | あり | 17.0 → 13.7 | 207 → 150 | 653 → 641 | 4.19% → 4.19% |
| 10 発話（3 回の平均） | なし | 14.8 → 11.1 | 144 → 108 | 593 → 870 | 4.19% → 4.19% |
| 1 時間（1 回） | あり | 508.6 → 442.7 | 2,774 → 2,080 | 719 → 690 | 4.34% → 4.35% |
| 1 時間（1 回） | なし | 412.7 → 332.8 | 1,908 → 1,556 | 903 → 870 | 4.34% → 4.36% |

- 消えた発話は無い。誤り率は Windows の読み上げ音声で、句読点を除いて数えた。CPU は 3 回分の合計（10 発話）。
- 話者識別なしは、「あり」で起動してから設定で切り替えて測った。10 発話で最大メモリが増えた原因は確認していない。
- v20 では、3 時間 15 分の録音・4.2 GB の取り込み・壊れた音声はやり直していない。

### セッション（2026-12-25 01:30–17:45 JST、PR 171〜177 を入れた Release）

対象の版は `acceptance-ledger.md` の「試験したビルド」。機器は前のセッションと同じ（Windows 10 LTSC 1809・i5-10310U・8 GB）。すべて持ち運び版。

| 項目 | v24 | v25 |
| --- | --- | --- |
| 3 時間 15 分の録音 → 保存 → 開き直し → 文字起こし | PASS | 未実施 |
| 4.2 GB の WAV の取り込み → 文字起こし → 開き直して 2 回保存 | PASS | 未実施 |
| 共有フォルダーの文書・音声・動画の文字起こし | FAIL（始まらない） | PASS |
| 共有フォルダーでの停止と再開・強制終了からの復旧・アプリごと共有に置いた通し | 未実施 | PASS |
| 録音の停止直後の強制終了、編集と認識の復旧、終了の確認 | PASS | PASS |
| FLAC での保存、バックアップ、前の版の文書とバックアップ | PASS | PASS（下の注） |
| 停止と再開（止めた直後に続ける 16 回）、キー操作、書き出し、2,000 発話以上の文書の編集 | PASS | PASS |
| 開けない理由の表示、日本語名のフォルダーへの移動 | PASS | PASS |
| 多チャンネル、一括処理、壊れた音声、前の版の声紋の引き継ぎ、小数の表記 | PASS | 未実施 |

v24 と v25 の差は PR 177（フォルダの同期を受け付けない保存先の判定と、画面の案内）だけなので、「未実施」の行は v24 の結果で足りるとした。

直した不具合:

- 文字起こしを止めてすぐ続けると、間の数十秒の発話が抜けることがある（v21 で 16 回中 3 回）。以前からあった不具合。PR 174 で直し、修正版の 16 回では抜けなし。
- 文書が共有フォルダーにあると「認識開始前の .vdoc 保存の永続化を確認できませんでした」で文字起こしが始まらない（利用者の報告）。v24 で同じエラーを再現し、PR 177 で直した。確認に使ったのは同じ PC の管理共有（`\\127.0.0.1\D$`）で、その後、利用者が持ち運び版で共有フォルダーの音声ファイルの読み込みから文字起こしまで成功と報告した。

v24 の 3 時間 15 分の録音: 停止 1.0 秒、保存 56 秒、文書 98 MB。録音中のメモリは全体で 873（10 分）→ 1,852 MB（190 分）。文字起こしは 1,841 秒（v19 は 2,091 秒）で、文字の無い 1 分は無い。4.2 GB の WAV の文字起こしは 2,191 秒。

1 時間の音声（1 回）:

| 話者識別 | 時間（秒、v21 → v24） | 文字の誤り率 | 終わって 1 分後のアプリのメモリ（専用、MB、v22 → v24） |
| --- | --- | --- | --- |
| あり | 440.6 → 417.8 | 4.35% → 4.35% | 681 → 415 |
| なし | 300.8 → 292.9 | 4.36% → 4.36% | 582 → 319 |

注:

- v25 の最大音量の録音は 1 回目が不合格だった。台本が止める前に録音が止まっていた。エラーの記録は無く、アプリが知らせなしに録音を止めるのは停止の操作だけで、機器への最後の手入力も同じ時刻ごろだった。試験の音が大きく、家族が止めたと後で確かめた。不具合ではない。同じ試験を続けて 6 回行い、すべて PASS。
- 前の版の声紋の引き継ぎは 1 回目が不合格だった。削除が一覧に出るのを 2.5 秒しか待たない台本の誤りで、待つように直して PASS。前の版（v22）でも約 2.6 秒かかる。
- インストーラー版は、この試験では SHA-256 の照合だけ。インストール、表示倍率 150%、実際のマイクの録音（1 分ほど、保存して開き直し）、USB メモリへの保存と開き直しは、利用者が同じ日に確かめて問題なしと報告した。

### 利用者の一晩の録音（2026-12-25 21:35 – 12-26 07:05 JST、インストール版 v25）

利用者が PC の音（動画）を一晩録音したものを、依頼を受けて止め、保存して確かめた。アプリは run 51721025124 と同じ版。

| 項目 | 結果 |
| --- | --- |
| 録音 | 9 時間 11 分 33 秒。音があるのは最初の 38 分で、残りは完全な無音（動画が終わったため。利用者に確認済み） |
| 停止・保存 | 停止は数秒、保存は約 82 秒、文書 98 MB（元の録音データ 4.2 GB）。応答なしは無い |
| アプリ本体のメモリ（専用） | 録音中 595 MB で横ばい、保存中は最大 494 MB（WebView2 は含まない） |
| 音声 | 529,486,528 フレームすべてが元の録音データと一致（差は 1/2^15 以内） |
| 文字起こし | 482 発話、20,646 文字。無音の間の発話は 0 件、時刻の逆転・重なり・5 秒を超える空きは無い。復旧用データとも一致 |
| 開き直し | 写しを開いて 4.4 秒。発話を表示 |

- 21:39 に音の出力先が変わり（USB ヘッドセットの接続と推測）、録音は一時停止のあと自動で続いた。抜いたときの動作は確かめていない。
- **不具合:** 出力先が変わった後に文書を開き直すと `playbackFailed` が出た。再生器が起動時に開いた出力を開き直さず、以後の再生をすべて捨てていた（起動し直すまで再生できない。コードで確認）。次に再生するときに今の既定の出力を開き直すように直した。止まっている間に出力を失っただけでは知らせない。実機での確認はこれから（PR 180、v26 以降）。
- 文字起こしの質は約 13 分を読んで確かめた。内容は追えるが、固有名詞の表記が揺れ、長く続く話の区切り（5〜7 秒ごと）で語が欠けたり重なったりする。正解文が無いので誤り率は出していない。

### セッション（2026-12-26 07:50–10:55 JST、PR 180・181 を入れた Release）

対象の版は `acceptance-ledger.md` の「試験したビルド」。機器は前のセッションと同じ。

**v26（上書きとアンインストール、インストール版）**

| 項目 | 結果 |
| --- | --- |
| v25 への上書き（`/S`） | PASS。91 秒。利用者データ 17 件は変化なし |
| 関連付けで `.vdoc` を開く（起動前） | PASS |
| アンインストール（`/S`、データを残す） | PASS。プログラム・ショートカット・アプリの一覧から消え、利用者データ 22 件と声紋 125 件は変化なし |

- 軽い所見: 上書きした後にアンインストールすると、レジストリの `HKCU\Software\Classes\.vdoc` に「VDoc Studio 文書」の値が残る。指す先の登録は無い。

**v27（自動の項目、持ち運び版）**

次はすべて PASS: 録音（FLAC）・保存・再生、停止と再開、録音の停止直後の強制終了、編集と認識の復旧、終了の確認、バックアップ、前の版の文書・バックアップ・声紋の引き継ぎ、キー操作、書き出し、長い文書の編集、一括処理、動画の取り込み、壊れた音声、共有フォルダー、日本語名のフォルダーへの移動。通知は、アプリの中と通知センターの一覧に出る。右下の表示は、これまでと同じく試験機では判定できない。

最大音量の録音、3 時間 15 分の録音、4 GB 超の取り込みは行っていない。

| 比べたもの（1 回） | 前の版 | v27 |
| --- | --- | --- |
| 利用者の録音の音がある 38 分: 文の途中で切れた発話 | 152（v25） | 102 |
| 同: 隣の発話との語の重なり | 24（v25） | 16 |
| 同: 発話数・文字数 | 461・20,610（v25） | 324・20,517 |
| 同: 認識の時間 | 392 秒（v25） | 353 秒 |
| 1 時間の音声、話者識別あり: 時間・誤り率・最大メモリ（専用） | 417.8 秒・4.35%・687 MB（v24） | 425.4 秒・4.35%・497 MB |
| 1 時間の音声、話者識別なし: 同 | 292.9 秒・4.36%・612 MB（v24） | 256.8 秒・4.34%・434 MB |

- 重なる発話の試験は、台本が件数（2 チャンネル 11 件、4 チャンネル 13 件）で判定するため不合格と出た。区切りの長さが 8 秒から 12 秒になり、続く発話がまとまって 8 件・10 件になったもの。本文を読んで比べ、残っていることを確かめた。ただし 4 チャンネルの 0.24 秒の「あっ。」は出なくなった（ライブラリが自信の低い短い発話を捨てる基準の変更によると推測）。
- 出力先が変わった後の再生（PR 180）は、実機では未確認。USB ヘッドセットの抜き差しと録音中のスリープは、未確認のままプレリリース 0.2.0 へ進む（2026-12-28 に hacomo さんが決定）。

## 5. 完了の判断

- P1 がすべて PASS、または「既知の制約」として理由と回避策を記録済み。
- 致命・高の FAIL が 0 件（音声の欠落・破損、データ消失、起動できない、編集の取り違えは致命か高）。
- P2・P3 の結果は `product-acceptance-2026-12-19.md` の判定に追記する材料にする。
- 2026-12-19 の Linux プレビューでは P1 は BLOCKED のまま。出荷判定はできない。
- 2026-12-19 の Windows 実機では P1 に FAIL が残り、出荷判定はできない。
- 2026-12-19 19:06–20:02 の是正後の再試験（`81325d4`）では対象の FAIL はすべて PASS。DIST-DEVICE-01・04 は Release の失敗で BLOCKED のため、出荷判定はまだできない。
- 2026-12-19 21:46–22:20 の `bf83387` の Release での再試験では、DIST-DEVICE-01・04 と WIN-DEVICE-04 の追加確認を含む対象の 10 項目がすべて PASS。P0/P1 の FAIL・再試験待ちは 0 件だが、BLOCKED / NOT RUN の P1 が残るので出荷判定はまだできない。
- 2026-12-23 の `b4fcfe1`・`5c7664c` の Release での試験では、見つけた不具合 3 件を是正して再試験で PASS。BLOCKED / NOT RUN の P1 が残るので出荷判定はまだできない。
