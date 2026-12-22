# 受け入れ台帳（正本）

出荷の判定に使う**唯一の台帳**（S5-001）。他の文書（`product-acceptance-2026-12-19.md`・`cursor-remaining-verification-2026-12-19.md`・各レビュー）は履歴・詳細として残し、判定はここだけで行う。

## 決まり

- 状態は次の語だけを使う: `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `是正済み・再試験待ち` / `既知の制約`。
- `PASS` には試験した SHA（成果物なら成果物の SHA-256 も）と証跡が要る。古い SHA の `PASS` を新しい main の `PASS` と読み替えない。
- `FAIL` を直したら `是正済み・再試験待ち` にし、是正のコミットを書く。`PASS` に戻すのは同じ試験を是正後の SHA でやり直したときだけ。
- 重さ（P0/P1）の `FAIL` または `是正済み・再試験待ち` が 1 件でも残っていれば、**出荷不可**。
- CI の成功・UI プレビューの確認は、実機の `PASS` の代わりにならない（下の「自動検査」と分けて書く）。

## 現在の判定（2026-12-23）

**出荷不可**（P0/P1 の FAIL は 0 件。BLOCKED / NOT RUN の P1 が残る）。2026-12-23 に `b4fcfe1` と、不具合 3 件を是正した `5c7664c`（どちらも PR 156 のブランチ）の Release を実機で試した。詳細は `cursor-remaining-verification-2026-12-19.md` §4 の同日のセッション。

### 前回（2026-12-20）

**出荷不可。** 2026-12-19 21:46–22:20 JST に `bf83387` の Release（run 50482277629）の成果物で再試験し、DIST-DEVICE-01・04、WIN-DEVICE-04（元に戻すで「保存済み」に戻る）が PASS になった。前回 PASS の AUD-DEVICE-01（5 分）・04・05、WIN-DEVICE-01・02、ED-DEVICE-02・13 も同じ成果物で PASS。P0/P1 の FAIL と是正済み・再試験待ちは 0 件。残る理由は次のとおり。

- 下の BLOCKED / NOT RUN の P1（AUD-DEVICE-02・03、ED-DEVICE-03・04、UI-DEVICE-01〜04 など）が残る。
- 再試験で見つけた要確認の点（ミニウィンドウを開いたままの IME、録音中のデバイス変更、改名後の上書きインストール）は `cursor-remaining-verification-2026-12-19.md` §4 の「セッション（2026-12-19 21:46–22:20 JST、bf83387 の Release）」に書いた。

## 現行 main の自動検査 baseline（2026-12-22）

| 検査 | 結果 | 対象 SHA | Workflow run | 証跡 |
|---|---|---|---|---|
| CI（Linux Rust・Windows Rust・Frontend） | PASS | `855f1870891e1a3b22ab0aa2800d02bee4e26320` | [#50878527651](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50878527651) | Linux Rust・Windows Rust・Frontend の3 jobすべて success。fmt・clippy・Rust workspace tests・Frontend typecheck/tests/build success |
| Docs（Markdown link/anchor・ASR bundle tests） | PASS | `855f1870891e1a3b22ab0aa2800d02bee4e26320` | [#50878527675](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50878527675) | docs job success |

読み方: この表は `855f187` の自動検査証跡を示す。以後 main にコード変更が入った場合は、その変更を含む SHA の CI を確認して更新する。docs のみの変更で CI が起動しない場合も、Docs workflow の証跡は別に記録する。

この baseline は自動検査の証跡だけを示す。実機項目の PASS は引き続き各行の試験 SHA と成果物にのみ有効であり、この SHA の実機 PASS を意味しない。P0-07 の手順は `p0-07-windows-acceptance-procedure.md`、性能の目標値（暫定）と実測は `performance.md`「性能の目標値」。

## 実機の項目

| ID | 重さ | 状態 | 試験 SHA | 環境 | 是正 | 次の操作 |
|---|---|---|---|---|---|---|
| AUD-DEVICE-01 30 分録音の停止 | P0 | PASS | bf83387（Release run 50482277629 の持ち運び ZIP `3FA4DB03…7632`） | Windows・内蔵マイク | 7b754e8（デバイスを開く待ち 10 秒・片付け 3 秒）、S1-001（終了処理の待ちに期限、停止が長引いたら状態欄で知らせる） | 今回は依頼どおり 5 分（30 分は 81325d4 で PASS）。録音中に既定のマイクが変わると `recordingDeviceLost` で止まる（AUD-DEVICE-02 の範囲。下の備考） |
| AUD-DEVICE-04 強制終了後の復旧 | P0 | PASS | b4fcfe1（Release run 51106912426 の持ち運び ZIP `F698DC78…EE11`） | Windows・内蔵マイク | 7b754e8（音声を付けた後に文書全体を送り直す）、S1-005（検査時と長さが違う録音は開かない） | 文字起こしは音声と別の文書に戻る。まとめて戻すかは要判断 |
| AUD-DEVICE-05 PC の音（ループバック） | P1 | PASS | 5c7664c（Release run 51126234694 の持ち運び ZIP `8723A9F1…0A34`） | Windows・ループバック | 7b754e8（同上。48 kHz が 16 kHz とみなされ 3 倍に伸びていた）、S1-003（無音の埋めが壁時計を越えない・停止後は埋めない） | 今回は約 11 秒（`b4fcfe1` で約 32 秒、一時停止あり）。ヘッドホン切替・Bluetooth 通話は未実施 |
| WIN-DEVICE-01 ミニウィンドウ | P1 | PASS | bf83387（Release run 50482277629 の持ち運び ZIP `3FA4DB03…7632`） | Windows | 7b754e8（ウィンドウを作るコマンドを非同期に） | ミニウィンドウを開いたままだと、主ウィンドウの本文で IME の入力が届かなかった（下の備考。要確認） |
| WIN-DEVICE-02 録音中の時間表示 | P1 | PASS | bf83387（Release run 50482277629 の持ち運び ZIP `3FA4DB03…7632`） | Windows・マイク・ループバック | 7b754e8（AUD-DEVICE-04 と同じ原因） | タスクバーの赤い帯・バッチの進み具合は未確認 |
| WIN-DEVICE-03 ホットワード・通知 | P1 | 既知の制約（差出人の表示） | 348949b | Windows・インストール版 | — | 題と本文は出る。差出人の表示は OS の版とショートカットの登録に依る |
| WIN-DEVICE-04 未保存の閉じる確認 | P0 | PASS | bf83387（Release run 50482277629 の持ち運び ZIP `3FA4DB03…7632`） | Windows | 7b754e8（保存の状態が変わったら必ず知らせる）、bf83387（Undo 履歴の位置で判定） | 元に戻すで保存時の本文に戻すと「保存済み」に戻ることも確認した |
| DIST-DEVICE-01 インストーラー | P0 | PASS | bf83387（NSIS `1F522931…BA9`） | Windows・ユーザー単位のインストール（`/S`） | 7b754e8（かな漢字表を Release で作る）、S4-001（ZIP・MSI・NSIS を展開して同梱物を照合）、6611d3a・c12773d（Release の失敗） | 名前が「VDoc Studio」になり、旧「Desktop ASR」と別のフォルダに入って両方が残る（下の備考） |
| DIST-DEVICE-02 上書きインストール | P1 | PASS | 4399364 → 348949b | Windows | — | 次の Release で再確認 |
| DIST-DEVICE-03 アンインストール | P1 | PASS | 4399364 | Windows | — | 次の Release で再確認 |
| DIST-DEVICE-04 持ち運び ZIP | P1 | PASS | 5c7664c（Release run 51126234694 の持ち運び ZIP `8723A9F1…0A34`） | Windows | 7b754e8・S4-001・6611d3a・c12773d | — |
| P0-07 K-01・K-06 編集の復旧 | P0 | PASS | b4fcfe1（Release run 51106912426 の持ち運び ZIP `F698DC78…EE11`） | Windows・内蔵ドライブ | — | K-02〜05・07・08、R-02・03 は NOT RUN |
| P0-07 S-02・S-04 保存先の異常 | P0 | PASS | 5c7664c（Release run 51126234694 の持ち運び ZIP `8723A9F1…0A34`） | Windows・内蔵ドライブ | 5c7664c（使用中を「権限なし」と案内していた） | S-01・03・05〜07、L-01〜03 は NOT RUN（USB・ネットワーク・長時間） |
| 起動直後の録音元の選択 | P1 | PASS | 5c7664c（Release run 51126234694 の持ち運び ZIP `8723A9F1…0A34`） | Windows | 6d73860（一覧が届かず押せないことがあった） | — |
| 停止・頭出しの時刻の表示 | P2 | PASS | 5c7664c（Release run 51126234694 の持ち運び ZIP `8723A9F1…0A34`） | Windows | 6d73860・101d1b1（止まっている間の位置を送る） | — |
| 最初の文字起こしの停止・再開 | P1 | PASS | 89b7e03（Release run 51148710836 の持ち運び ZIP `B530024B…744A`） | Windows | 89b7e03（途中で止められなかった） | — |
| ED-DEVICE-01/05/06/12 編集・IME | P1 | PASS | 348949b | Windows・Microsoft IME | — | 次の Release で再確認 |
| ED-DEVICE-02 変換中に Final が届く | P1 | PASS | bf83387（Release run 50482277629 の持ち運び ZIP `3FA4DB03…7632`） | Windows・Microsoft IME・ループバック | S3-002（変換を始めた時点の版で書く） | — |
| ED-DEVICE-13 変更履歴・編集者名 | P1 | PASS | bf83387（Release run 50482277629 の持ち運び ZIP `3FA4DB03…7632`） | Windows | 7b754e8（決めた名前だけを渡す） | 改行を含む本文の 1 セル・名前を入れて再起動・別ログイン名は前回から未完了 |
| PERF-DEVICE-04 10 万発話の編集 | P2 | 既知の制約 | 348949b | Windows i5-10310U | — | 1 万発話は中央値 36 ms。想定は 1 本あたり数時間（1 万発話前後） |
| §3.2 設定の見出しの説明 | P2 | PASS | 348949b | Windows・WebView2 | 411bbe9 | — |
| AUD-DEVICE-02/03、ED-DEVICE-03/04、UI-DEVICE-01〜04、PERF-DEVICE-01〜03/05、MW-001、NOTIF-001、UX-002、ROBUST-004 | P1〜P3 | BLOCKED / NOT RUN | 348949b | Windows | — | 詳細は `cursor-remaining-verification-2026-12-19.md`。出荷までに P1 は PASS か既知の制約にする |

## 自動検査（実機の代わりにはしない）

| 範囲 | 内容 | 最後に確かめた SHA |
|---|---|---|
| CI（ci.yml） | Linux Rust・Windows Rust・Frontend（fmt・clippy・全テスト・型検査・ビルド・第三者表記） | main の最新（GitHub Actions） |
| 文書（docs.yml） | 相対リンク・同梱物の検査の道具の試験 | 同上 |
| Release（release.yml） | 英語モデルの SHA-256、ステージの必須物、ZIP・MSI・NSIS の中身とステージの一致 | bf83387 で成功（run 50482277629）。成果物の SHA-256 は `SHA256SUMS.txt` と一致（実機で照合） |

## Release の失敗の原因（81325d4）

実機の記録の見立て（`\r` が残る）は一部だけ当たっていた。順に 3 つあった。

1. **主因**: 「Read ASR source」の `grep -E '^[A-Z_]+='` が数字を含む名前を拾わず、`EN_MODEL_SHA256` が環境に入っていなかった（空の値と比べていた。ステップの env 表示にこの行が無かったのはこのため）。`^[A-Z0-9_]+=` に直し、期待値が無ければ分かる形で止める（6611d3a）。
2. Windows のチェックアウトで `asr-source.env` が CRLF になり得るので、`*.env` を LF に固定し、読み込みで `\r` を除く（e7bfdd8）。
3. 1 を直すと MSI の作成で止まった。.vdoc の関連付けの日本語名が、MSI の既定（en-US・コードページ 1252）で表せない。MSI を ja-JP（932）で作る（c12773d）。MSI のファイル名は `…_ja-JP.msi` になる。

## 実機の記録で気づいた点の扱い（81325d4 の再試験）

| 点 | 扱い |
|---|---|
| 元に戻すで保存時の本文に戻しても「未保存」のまま | 直した。Undo 履歴の位置を覚え、保存した位置へ戻れば「保存済み」。履歴に残らない変更（ASR の追記など）の後は戻らない。テスト `元に戻すで保存した内容に戻ると未保存でなくなる…` |
| 発話から再生すると 01:01.5〜01:02.1 で巻き戻るように見えた | 1 秒ごとの観察で、発話の終わりで止まって再開した可能性がある。次の再試験で、聞き直し支援（発話の終わりで止まる・繰り返す）の設定と合わせて確かめる |
| 「破棄して続行」で捨てた新規文書の録音が次の起動で復旧の候補に残る | 仕様どおり（録音の音声は自動では消さない。基本仕様 16.26.4）。候補から「削除」で消せる |

## 実機の記録で気づいた点の扱い（bf83387 の再試験）

| 点 | 扱い |
|---|---|
| 設定のパネルを開いたまま閉じる要求を送ると、確認も出ず閉じもしない | 直した。終了・未保存の確認（重なり順 40）が設定のパネル（50・51）の裏に隠れていた。× ボタンでも同じだった。確認を 60 にして最前面に出す。次の Release で、設定のパネルを開いたまま × で閉じて確認が出ることを確かめる |
| ミニウィンドウを開いたままだと主ウィンドウの本文に IME の入力が届かない | 試験の道具（`SetForegroundWindow` と `keybd_event`）では、Windows が別プロセスからの前面化を拒むことがあり、原因は確定していない。ミニウィンドウは開くときに `focused(true)` でフォーカスを取り、開き直すときも `set_focus` していたので、開いても取らないようにした（主のウィンドウに入力が残る）。次の Release で、人の手でミニウィンドウを開いたまま本文に打てるかを確かめる |
| 録音中に OS の既定のマイクが変わると `recordingDeviceLost` で録音が止まる | 仕様を決めて実装した（契約 0.39.0）。デバイスを失ったら録音を止めず一時停止にし、設定のデバイス（開けなければ OS の既定）を 0.5 秒ごとに開き直す。開けたら、音（RMS 0.02 以上が 0.1 秒）を検出した時点で自動で再開し、検出の直前 0.3 秒も残す。失ってから再開までは一時停止と同じ扱いで、録音ファイルの時間軸は詰めた一本になる（欠落にはしない）。開き直している間は手で再開できず、停止はできる。新しいデバイスの形式（48 kHz ステレオなど）は録音ファイルの形式に揃える。次の Release で、録音中に USB ヘッドセットをつなぎ、一時停止→声で再開することを確かめる（AUD-DEVICE-02） |
| 改名で旧「Desktop ASR」が上書きされず両方残る | 既知の制約。製品名を変えたので NSIS のインストール先とアンインストールの登録が別になる。データ（`app.desktop-asr.desktop`）は共通で引き継がれる。案内は `distribution.md` の冒頭（旧版を先にアンインストール）。DIST-DEVICE-02 は新しい名前どうしの上書きで次の Release から試す |
| 「破棄して続行」で捨てた録音のジャーナルが残るときと残らないときがある | 確かめる。今回消えていた 1 本はデバイスの喪失で止まった録音で、ほかは残っていた。捨てた録音を消すかは、自動では消さない方針（16.26.4）と合わせて次の再試験で再現手順を取る |
