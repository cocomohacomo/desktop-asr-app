# ADR-0007: 確定後の自動置き換えと提案（16.37.2）

- 状態: 採用
- 日付: 2026-12-07
- 関連: 基本仕様 16.37.2・16.20.8・7 章、契約 v0.17.0（`ApplySuggestion`・`DismissSuggestion`）、ui-state-contract U1・U2

## 1. 入力

ASR ライブラリは確定（`FINAL`）の後に、別のイベントで次を届ける（sherpa-embed-asr の docs/SEIBUNKA.md・LFM_CORRECTION.md・HOMOPHONE.md）。

| イベント | 中身 |
|---|---|
| `NORMALIZED` | 正文（`text`）。補正が採られた後に同じ確定の正文を出し直すことがある。`correction_options.choices` に同音語の選択肢（`at`・`len` は正文の文字数） |
| `CORRECTION`（`correction_applied = 1`） | ライブラリが採った補正（`text` = 新しい文） |
| `CORRECTION`（`correction_applied = 0`） | 提案。`correction_options` = `[{text, prob}]`。NULL は選択肢の無い結果（提案にしない） |

どの確定のものかは、確定と同じストリームの `t0_unix` / `t1_unix` で結びつける（コアは確定を Segment にしたときに記録する）。

## 2. 判断（`crates/app-core/src/text_stage.rs`）

- 置き換える: Segment が編集されておらず（`editProtected = false`）、本文が機械の最後に出した文のまま。正文と採用された補正。変わった範囲だけ差し替え、残る文字の時刻と話者は保つ（新しい文字は時刻なし、前の文字の話者）。1 回 = 1 Undo 単位（ラベル「正文化」「文脈補正」）。編集済みの印は付けない。
- 提案にする: 編集済み・本文が変わっている Segment への正文と採用された補正、採用されていない補正、同音語の候補。提案は作ったときの本文と範囲を持ち、射影のたびに今の本文の上で位置を求め直す（前の部分が同じならそのまま、違えば対象の文字列が 1 か所だけある場所）。求められなければ出さない。
- 何もしない: 再認識の対象（ロック中）の Segment、知らない確定のイベント。
- 同じ箇所の候補（同音語の選択肢、補正の選択肢）は 1 つの組。適用・取り下げで組ごと消える。
- 提案は .vdoc に保存しない（開き直すと消える）。正文の出し直しは前の正文・同音語の提案を置き換える。

## 3. 契約（v0.17.0）

- `ApplySuggestion { baseDocRevision, segmentId, suggestionId }`: 利用者の編集（`CommitSegmentEdit` と同じ。編集済みになり、1 Undo 単位）。使えなくなった提案は `UnknownItem`、ロック中は `Locked`、古い版は `StaleRevision`。
- `DismissSuggestion { segmentId, suggestionId }`: 本文を変えない。Undo の対象外。
- `SegmentView.autoReplaced`（U1）: コアは、置き換えた文のままで編集されていない間だけ出す。編集・Undo で消える。いつまで見せるかは UI が `at`（置き換えた版）で決める（推奨: 次の利用者の操作まで、または数秒でフェード）。
- `SegmentView.suggestions`（U2）: 同じ `from`/`to` の提案は同じ箇所の候補として並べて見せる。

## 4. 未実装（後続）

- 再認識で作り直した Segment への正文・補正（再認識の確定は完了まで文書へ入れないため、今は結びつけない）。
- ライブラリへの同音語の選択の通知（`asr_engine_choose_homophone`。書き出しとライブラリ側の文脈に効く）。
