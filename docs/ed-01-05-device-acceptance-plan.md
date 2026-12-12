# ED-01〜05: IME・編集整合性の実機受け入れ試験

- 対象ブランチ/コミット: 実施時に記録する
- 対象アプリ: Windows Tauri build + WebView2
- 原則: 自動CIはコンパイル・単体試験の補助であり、実IMEと実画面の受け入れを代替しない
- 音声保全: 試験中は既知のfixture音声とテスト用プロジェクトを使い、元ファイルの上書きを禁止する

## 実施環境と証跡

実施ごとに次を記録する。
- Windows version/build、WebView2 Runtime version、アプリbuild SHA
- IME名/version、入力モード、キーボード/マウス操作方式
- テストfixture project/audio hash
- 操作動画または画面記録、app log、Core revision/event trace
- 各ケースの前後Document snapshot、本文、Segment/Chunk ID、character timing、speaker spans
- Pass/Fail、再現手順、関連Issue/PR

最低限Microsoft Japanese IMEを対象とする。別IMEをサポート対象にする場合は同じケースを繰り返す。

## ED-01: WebView2実IMEの選択・変換・確定・取消

1. 複数Segmentにまたがる本文範囲をマウスとShift+上下の両方で選択する。
2. 選択境界が書記素の途中に入らないこと、表示上の選択範囲とTextSpanが一致することを確認する。
3. 日本語を入力してIME候補を表示し、候補移動・変換・再変換・確定・取消を行う。
4. 確定後、選択範囲だけが置換され、前後の本文・文字時刻・話者spanが保持されることを確認する。
5. 取消時は本文/revision/Undo履歴に確定前の変更が残らないことを確認する。
6. 同じ操作をSegment先頭/末尾、改行前後、複数Chunkにまたがる範囲で行う。

Pass条件: composition中に確定文字が二重挿入されない。取消で本文が変化しない。確定結果が一つの編集操作としてUndo/Redoできる。選択範囲とcaretが期待位置に残る。

## ED-02: IME composition中のASR Final到着

次の3パターンを同じfixtureで検証する。
- IME候補表示中に別SegmentへFinalを到着させ、その後IME確定
- IME候補表示中にFinalを到着させ、その後IME取消
- composition開始直前/確定直後にFinalが到着する境界ケース

各ケースで次を記録する。
- composition開始時のDocument revision
- Final受信時/Actor適用時/IME commit時のrevisionとイベント順
- composition前後のSegment ID・Chunk ID
- 本文、選択範囲、caret、時刻、話者span

Pass条件: Finalの追加が編集中のIME文字列を消さない。IME確定が新着Finalを巻き戻さない。Finalの時刻と話者情報が保持される。競合時に拒否する設計なら、編集文字列を失わず明示的な結果を返す。UIとCoreの本文が一致する。

## ED-03: 話者操作とUndo/Redoの複合試験

以下を複数Segment/Chunkに対して組み合わせる。
- 話者統合
- 話者削除と未割当化/再割当
- 複数Segmentへの一括割当
- 本文編集との連続Undo/Redo
- 同じ操作の繰り返しと、Undo stackの先頭/末尾

Pass条件: Undo単位ごとに話者一覧、speaker spans、本文、時刻が同時に元へ戻る。Redoで同じ状態へ戻る。削除済みSpeaker IDがspanに残らない。無関係なSegmentやChunkが変更されない。

## ED-04: stale revision / locked Segment拒否の非破壊性

1. revision NのDocument snapshotを取得する。
2. 別操作でrevisionを進め、Nをbase revisionにしたTextOpを送る。
3. 再認識中ロックSegmentを含むTextOpを送る。
4. 複数Segment操作の片方だけがlocked/staleとなるケースも試す。

拒否前後で比較するもの:
- 全Segment本文とID
- 全Chunk ID/range
- character alignment/timing
- speaker spans
- document lineage
- revisionとUndo/Redo状態

Pass条件: RejectCodeが期待どおりで、拒否操作の前後にDocument/Undo状態の部分変更が一切ない。複合操作は全体が拒否されるか、契約に明示された単位で原子的に適用される。

## ED-05: Chunk境界をまたぐ選択・編集

fixtureには少なくとも3 Chunk、各Chunkに複数Segment、異なるSpeakerを含める。
- 最初のSegmentから最後のSegmentまで選択
- Chunk境界ちょうどの範囲
- 空Segmentが存在しない境界での隣接Segment跨ぎ
- 選択範囲の削除/置換/貼り付け
- Undo/Redo
- Segment削除後に残るChunk/lineage参照を検証

Pass条件: 時刻未定Segmentを新規生成しない。Segmentは必ず既存Chunkに関連付く。Chunk range/lineageの不整合や重複が発生しない。先頭/末尾の端点でoff-by-oneがない。本文とselection projectionが一致する。

## 最終合格ゲート

ED-01〜05をすべて2回以上再現し、各回の証跡をPRへ添付する。IME composition中にFinalを到着させるED-02は最低10回繰り返す。本文/音声/時刻/話者情報の欠損、二重適用、UIとCoreの不一致が1件でもあればFailとし、修正後に全ケースを再実行する。
