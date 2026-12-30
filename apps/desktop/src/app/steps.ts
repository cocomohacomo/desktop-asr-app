/** キー 1 回で動かす量。操作と、その量を書く文言の両方がここを読む。 */
export const SEEK_SECONDS = 3;
/** 再生の速さ（倍）。 */
export const RATE_STEP = 0.1;
/** 音量（%）。 */
export const VOLUME_STEP_PERCENT = 5;
/** 境界を細かく動かす（ミリ秒）。 */
export const FINE_STEP_MS = 10;
/** チャンクの端を動かす（ミリ秒）。 */
export const CHUNK_EDGE_STEP_MS = 50;
/** バックアップの間隔（分）。コアの backup.rs `valid_backup_minutes` と同じ範囲。 */
export const BACKUP_MINUTES = { min: 10, max: 60, step: 10 } as const;
