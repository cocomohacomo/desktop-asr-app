import type { PartialView } from "@desktop-asr/contract";

/**
 * Partial の描画間引き（AT-004）。
 * 高頻度に届いても「最新 generation だけ」を残し、フレーム単位で出す。
 */
export class PartialDisplayBuffer {
  private _pending: PartialView | null = null;
  private _clearedJobId: string | null = null;
  private _flushScheduled = false;

  /** 到達した Partial をバッファへ載せる（古い generation は捨てる）。 */
  push(partial: PartialView): void {
    this._clearedJobId = null;
    if (
      this._pending &&
      this._pending.jobId === partial.jobId &&
      this._pending.generation > partial.generation
    ) {
      return;
    }
    this._pending = partial;
  }

  clear(jobId: string): void {
    if (this._pending?.jobId === jobId) this._pending = null;
    this._clearedJobId = jobId;
  }

  /**
   * rAF 相当で1回だけ取り出す。呼び出し側が schedule する。
   * @returns 表示する Partial、またはクリア後は null
   */
  takeForPaint(): PartialView | null {
    this._flushScheduled = false;
    if (this._clearedJobId) {
      this._clearedJobId = null;
      return null;
    }
    return this._pending;
  }

  markScheduled(): boolean {
    if (this._flushScheduled) return false;
    this._flushScheduled = true;
    return true;
  }

  get pending(): PartialView | null {
    return this._pending;
  }
}
