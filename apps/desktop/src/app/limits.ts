/**
 * 画面の文言と動作の両方で使う数。文言へは `tr(…, { … })` で渡し、文に数を直接書かない。
 * コアにもある数は、ここだけを変えてもコアは変わらない（`limits.test.ts` が違いを見つける）。
 */

/** 「戻る」「進む」で動く秒数。 */
export const SEEK_SECONDS = 3;
/** 再生の速さを 1 回で変える量（倍）と、選べる範囲（コアの `RATE_RANGE`）。 */
export const RATE_STEP = 0.1;
export const RATE_MIN = 0.5;
export const RATE_MAX = 5;
/** 音量を 1 回で変える量（%）。 */
export const VOLUME_STEP_PERCENT = 5;
/** タイムラインのカーソルを動かす量（ミリ秒）。標準と、細かく動かすとき。 */
export const CURSOR_STEP_MS = 100;
export const CURSOR_FINE_MS = 10;
/** 境界を細かく動かす量と、チャンクの端を動かす量（ミリ秒）。 */
export const BOUNDARY_FINE_MS = 10;
export const CHUNK_EDGE_MS = 50;
/** 新しく作るチャンクのいちばん短い長さ（ミリ秒。コアの `MIN_NEW_CHUNK_MS`）と、はじめに選ぶ長さの上限（秒）。 */
export const NEW_CHUNK_MIN_MS = 500;
export const NEW_CHUNK_SPAN_SECONDS = 30;
/** 辞書の用語・読み・表示ゆらぎ・辞書名の長さ（コアの `MAX_TEXT_CHARS`）。 */
export const DICTIONARY_TEXT_MAX = 64;
/** 取り込める CSV の大きさ（MB。コアの `MAX_CSV_BYTES`）。 */
export const CSV_MAX_MB = 16;
/** 声紋バックアップのパスフレーズの長さ（コアの `MIN_PASSPHRASE_CHARS`）。 */
export const PASSPHRASE_MIN = 8;
/** 声紋の登録に使う声の長さ（秒。コアの `ENROLL_SECONDS`）と、声と雑音の差（dB。コアの `MIN_SNR_DB`）。 */
export const ENROLL_MIN_SECONDS = 3;
export const ENROLL_MAX_SECONDS = 120;
export const ENROLL_SNR_DB = 10;
/** 自動のバックアップの間隔（分。コアの `BACKUP_RANGE`・`MINUTES_STEP`）。 */
export const BACKUP_MIN_MINUTES = 10;
export const BACKUP_MAX_MINUTES = 60;
/** 自動保存の間隔の上限（分。コアの `AUTOSAVE_RANGE`）。 */
export const AUTOSAVE_MAX_MINUTES = 120;
export const MINUTES_STEP = 10;
