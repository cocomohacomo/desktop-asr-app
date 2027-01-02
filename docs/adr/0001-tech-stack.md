# ADR-0001 技術スタック

- 状態: 採用
- 日付: 2026-12-05
- 詳細: docs/implementation-code-plan.md §2（各層の採用技術）

## 背景

製品コードの言語・UIフレームワークを決める必要があった。UIはローカルの Cursor + pen.dev でデザインと並行して開発する。ASRライブラリ sherpa-embed-asr は C ABI と C# ラッパーを提供している（docs/asr-integration-assessment.md）。

同日に2つの案が並行して作られた。

- 案1: C# / .NET 10 + Avalonia（このブランチで M0・M1 として実装済みだった）
- 案2: Tauri 2 + React + TypeScript + Rust（implementation-code-plan.md）

## 決定

案2を採用する（2026-12-05 ユーザー決定）。

| 層 | 採用 |
|---|---|
| デスクトップシェル | Tauri 2 |
| UI | React + TypeScript + Vite。本文エディターは発話ごとの独自の編集欄（当初の CodeMirror 6 を基盤にする案は採っていない） |
| コア | Rust（Cargo workspace） |
| ASR接続 | `asr_c_api.h` から bindgen でFFIを生成し、同一プロセスで呼ぶ。C#ラッパーは使わない |
| UIとコアの型共有 | ts-rs（Rust → TypeScript 生成） |
| 初期対象OS | Windows 11 x64 を一次対象。他OSは二次 |

## 理由

- pen.dev のデザインからコードへの変換はWeb系のコードを出力する。Avaloniaではそれを使えず、UIを二度作ることになる。ローカルで pen.dev を使ってUIを進める前提では、これが決め手になった。
- Rust は C ABI を GC なしで直接呼べ、コールバック内のコピー・スレッド制御を厳密に書ける（C#ラッパーの配列コピー・GC負荷の課題がない）。
- Tauri は Electron よりメモリ使用量が小さい（16.18.11）。

## 却下案

- .NET + Avalonia: pen.dev の出力を流用できない。M0・M1 の実装はあったが、移植コストのほうが小さいと判断した。
- React UI + .NET コア（WebViewと.NETの橋渡し）: 事例が少なく検証コストが大きい。
- Electron: メモリ使用量が大きい。

## 影響

- 案1で実装した C# のドメイン層は Rust の `crates/domain`・`crates/editing`・`crates/events` へ移植し、削除した。設計判断と仕様解釈（ADR-0002）はそのまま引き継ぐ。
- CI は Rust（cargo test / clippy）と UI（vitest 等）へ置き換える。
