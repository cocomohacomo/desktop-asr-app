# 受け入れ台帳（正本）

出荷の判定に使う**唯一の台帳**（S5-001）。他の文書（`product-acceptance-2026-12-19.md`・`cursor-remaining-verification-2026-12-19.md`・各レビュー）は履歴・詳細として残し、判定はここだけで行う。

## 決まり

- 状態は次の語だけを使う: `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `是正済み・再試験待ち` / `既知の制約`。
- `PASS` には試験した SHA（成果物なら成果物の SHA-256 も）と証跡が要る。古い SHA の `PASS` を新しい main の `PASS` と読み替えない。
- `FAIL` を直したら `是正済み・再試験待ち` にし、是正のコミットを書く。`PASS` に戻すのは同じ試験を是正後の SHA でやり直したときだけ。
- 重さ（P0/P1）の `FAIL` または `是正済み・再試験待ち` が 1 件でも残っていれば、**出荷不可**。
- CI の成功・UI プレビューの確認は、実機の `PASS` の代わりにならない（下の「自動検査」と分けて書く）。

## 現在の判定（2026-12-19）

**出荷不可。** 2026-12-19 19:06–20:02 JST に `81325d4` の持ち運び版で再試験し、録音（AUD-DEVICE-01・04・05）、画面（WIN-DEVICE-01・02・04）、ED-DEVICE-13、ED-DEVICE-02 は PASS になった。残る理由は次のとおり。

- DIST-DEVICE-01（P0）・04（P1）が BLOCKED。`81325d4` の Release（run 50472577569）が「Fetch English model」で失敗し、成果物ができない。`asr-source.env` を `grep >> $GITHUB_ENV` で読むとき、Windows のランナーで改行が CRLF になり、`EN_MODEL_SHA256` の値の末尾に `\r` が残る（取得したモデルの SHA-256 は `asr-source.env` と一致している）。
- 下の BLOCKED / NOT RUN の P1 が残る。

詳細は `cursor-remaining-verification-2026-12-19.md` §4 の「セッション（2026-12-19 19:06–20:02 JST、是正後の再試験）」。

## 実機の項目

| ID | 重さ | 状態 | 試験 SHA | 環境 | 是正 | 次の操作 |
|---|---|---|---|---|---|---|
| AUD-DEVICE-01 30 分録音の停止 | P0 | PASS | 81325d4（持ち運び版 exe `98054C5D…EEB4`） | Windows・マイク | 7b754e8（デバイスを開く待ち 10 秒・片付け 3 秒）、S1-001（終了処理の待ちに期限、停止が長引いたら状態欄で知らせる） | 次の Release の成果物で再確認 |
| AUD-DEVICE-04 強制終了後の復旧 | P0 | PASS | 81325d4（同上） | Windows・ループバック | 7b754e8（音声を付けた後に文書全体を送り直す）、S1-005（検査時と長さが違う録音は開かない） | 次の Release の成果物で再確認 |
| AUD-DEVICE-05 PC の音（ループバック） | P1 | PASS | 81325d4（同上） | Windows・ループバック | 7b754e8（同上。48 kHz が 16 kHz とみなされ 3 倍に伸びていた）、S1-003（無音の埋めが壁時計を越えない・停止後は埋めない） | ヘッドホン切替・Bluetooth 通話は未実施（AUD-DEVICE-02 と同じく抜き差しする人が要る） |
| WIN-DEVICE-01 ミニウィンドウ | P1 | PASS | 81325d4（同上） | Windows | 7b754e8（ウィンドウを作るコマンドを非同期に） | — |
| WIN-DEVICE-02 録音中の時間表示 | P1 | PASS | 81325d4（同上） | Windows・マイク・ループバック | 7b754e8（AUD-DEVICE-04 と同じ原因） | タスクバーの赤い帯・バッチの進み具合は未確認（前回と同じ） |
| WIN-DEVICE-03 ホットワード・通知 | P1 | 既知の制約（差出人の表示） | 348949b | Windows・インストール版 | — | 題と本文は出る。差出人の表示は OS の版とショートカットの登録に依る |
| WIN-DEVICE-04 未保存の閉じる確認 | P0 | PASS | 81325d4（持ち運び版 exe `98054C5D…EEB4`） | Windows | 7b754e8（保存の状態が変わったら必ず知らせる） | 元に戻すで保存時の本文に戻しても「未保存」のまま（編集の回数で判定するため。確認が余分に出る側で、失う側ではない）。直すかは別に決める |
| DIST-DEVICE-01 インストーラー | P0 | BLOCKED | 81325d4（Release run 50472577569 が失敗） | Windows | 7b754e8（かな漢字表を Release で作る）、S4-001（ZIP・MSI・NSIS を展開して同梱物を照合） | Release の「Fetch English model」を直す（`asr-source.env` の値から `\r` を除く）→ Release を main で実行 → NSIS で起動し、`seibunka_unavailable` が出ない |
| DIST-DEVICE-02 上書きインストール | P1 | PASS | 4399364 → 348949b | Windows | — | 次の Release で再確認 |
| DIST-DEVICE-03 アンインストール | P1 | PASS | 4399364 | Windows | — | 次の Release で再確認 |
| DIST-DEVICE-04 持ち運び ZIP | P1 | BLOCKED | 81325d4（Release run 50472577569 が失敗） | Windows | 7b754e8・S4-001 | DIST-DEVICE-01 と同じ。Release の ZIP を展開して起動、正文化が使える。手元で作った `81325d4` の ZIP（`DDC06D05…759C`）では `seibunka` の警告は出なかったが、Release の成果物ではないので判定に使わない |
| ED-DEVICE-01/05/06/12 編集・IME | P1 | PASS | 348949b | Windows・Microsoft IME | — | 次の Release で再確認 |
| ED-DEVICE-02 変換中に Final が届く | P1 | PASS | 81325d4（持ち運び版 exe `98054C5D…EEB4`） | Windows・Microsoft IME・ループバック | S3-002（変換を始めた時点の版で書く） | 次の Release の成果物で再確認 |
| ED-DEVICE-13 変更履歴・編集者名 | P1 | PASS | 81325d4（同上） | Windows | 7b754e8（決めた名前だけを渡す） | 改行を含む本文の 1 セル・名前を入れて再起動・別ログイン名は前回から未完了 |
| PERF-DEVICE-04 10 万発話の編集 | P2 | 既知の制約 | 348949b | Windows i5-10310U | — | 1 万発話は中央値 36 ms。想定は 1 本あたり数時間（1 万発話前後） |
| §3.2 設定の見出しの説明 | P2 | PASS | 348949b | Windows・WebView2 | 411bbe9 | — |
| AUD-DEVICE-02/03、ED-DEVICE-03/04、UI-DEVICE-01〜04、PERF-DEVICE-01〜03/05、MW-001、NOTIF-001、UX-002、ROBUST-004 | P1〜P3 | BLOCKED / NOT RUN | 348949b | Windows | — | 詳細は `cursor-remaining-verification-2026-12-19.md`。出荷までに P1 は PASS か既知の制約にする |

## 自動検査（実機の代わりにはしない）

| 範囲 | 内容 | 最後に確かめた SHA |
|---|---|---|
| CI（ci.yml） | Linux Rust・Windows Rust・Frontend（fmt・clippy・全テスト・型検査・ビルド・第三者表記） | main の最新（GitHub Actions） |
| 文書（docs.yml） | 相対リンク・同梱物の検査の道具の試験 | 同上 |
| Release（release.yml） | 英語モデルの SHA-256、ステージの必須物、ZIP・MSI・NSIS の中身とステージの一致 | 81325d4 で失敗（run 50472577569、「Fetch English model」の SHA-256 照合。期待値の末尾に `\r`） |
