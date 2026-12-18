# Cursor 向け 残課題の検証指示書（2026-12-19）

対象リポジトリ: `cocomohacomo/desktop-asr-app`（`main` の最新。少なくとも `3d272a5` 以降）
位置づけ: 出荷判定（`product-acceptance-2026-12-19.md`）で「条件付き」とした残りを、Cursor が実機で確かめて記録するための指示書。
詳しい手順の正本は `cursor-real-device-verification-plan.md`（以下「計画書」）。本書は **何が残っているか・どの順で・何を見れば合格か** をまとめる。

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
- 左の一覧が「この PC」（表示・編集と再生・コピーと書き出し）と「アプリ共通」（認識〜設定とデータの管理）に分かれ、最後に「このアプリについて」。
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

## 5. 完了の判断

- P1 がすべて PASS、または「既知の制約」として理由と回避策を記録済み。
- 致命・高の FAIL が 0 件（音声の欠落・破損、データ消失、起動できない、編集の取り違えは致命か高）。
- P2・P3 の結果は `product-acceptance-2026-12-19.md` の判定に追記する材料にする。
- 2026-12-19 の Linux プレビューでは P1 は BLOCKED のまま。出荷判定はできない。
