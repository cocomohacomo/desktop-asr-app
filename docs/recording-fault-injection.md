# 録音・永続化の障害注入検証（R09）

この表は自動テストが保証する範囲と、実機でしか確認できない範囲を分離する。
CIの成功を電源断・媒体故障の完全保証と読み替えない。

| 障害・境界 | 自動検証 | 検証内容 |
|---|---|---|
| 部分ブロック書き込み | `journal::tests::disk_full_keeps_captured_audio_and_retries` | 書き込み途中で容量不足を発生させ、永続化境界を進めず、未保存PCMを保持して再試行する |
| 複数ブロック中の失敗 | `journal::tests::multi_block_persist_compacts_once_and_retains_only_unwritten_suffix` | 成功済みprefixと失敗suffixを分離し、再試行で音声順序を復元する |
| fsync失敗 | `journal::tests::sync_failure_keeps_audio_and_retries_without_advancing_durability` | 書き込み成功後の同期失敗を注入し、書きかけを切り詰め、境界を進めず再試行する |
| 強制終了相当の末尾破損 | `journal::tests::recovery_drops_a_torn_tail` | ブロック途中で切れたジャーナルを再読込し、最後の完全ブロックまで復旧する |
| ブロック破損 | `journal::tests::recovery_stops_at_a_corrupt_block` | CRC不一致位置より後ろを採用しない |
| リングバッファ満杯 | `capture::tests::queued_pre_overrun_audio_is_returned_before_the_gap_counter` | 先に受信済みの音声を先に返し、欠落カウンタを境界として後続音声と分離する |
| 入力欠落・時間軸 | `recorder::tests::dropped_input_is_filled_with_silence_and_reported` | 欠落区間を無音で埋め、後続音声の位置とgap情報を維持する |
| gap補助ファイル書き込み失敗 | `recorder::tests::gap_sidecar_failure_keeps_silence_and_following_audio_in_timeline` | 補助情報が書けなくても無音と後続音声の時間軸を保ち、録音を停止する |
| 緊急退避・再統合 | `recorder::tests::unsaved_tail_can_be_persisted_as_an_emergency_part`、`recorder::tests::spilled_part_and_last_audio_are_merged_into_the_journal` | 未保存末尾を独立ジャーナルへ退避し、復旧可能な状態で再統合する |
| ディスク回復後の再試行 | `recorder::tests::unsaved_tail_is_kept_until_it_can_be_written` | 書き込み不能中に末尾を保持し、復帰後に二重化なく追記する |

## CIで実行する検査

```bash
cargo test -p audio --all-features
cargo test --workspace --all-features --locked
```

通常のCIでは実機マイク、物理的なディスク満杯、OS強制終了、電源断を発生させない。
これらは別途、試験用ボリュームと実機で実施する。

## 実機で残る検証

- 録音中に試験用ボリュームを満杯にし、別ボリュームへの緊急退避と復旧を確認する。
- USBストレージの切断・再接続時に、未保存音声とgapの時間軸を確認する。
- 録音中のプロセス強制終了後に再起動し、ジャーナルと退避ファイルを復旧する。
- OSの強制再起動または電源断後に、最後に同期成功した境界が復旧されることを確認する。
- 復旧後の音声フレーム数、SHA-256、gap位置、重複・欠落の有無を記録する。

物理的な電源断・ストレージコントローラの揮発キャッシュまで含む耐久性は、ソフトウェアの障害注入だけでは証明できない。
