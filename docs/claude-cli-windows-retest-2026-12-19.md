# Claude Code（CLI）で Windows 実機の再試験をする（2026-12-19）

Cursor のターミナルで Claude Code を動かし、2026-12-19 の Windows 実機で FAIL だった項目だけを試し直す手順です。
試験の中身は `cursor-remaining-verification-2026-12-19.md` の「是正と再試験の依頼」にあります。
この文書には、CLI の用意と、Claude Code に渡す指示文を書きます。

## 1. CLI の用意（初回だけ）

Cursor のターミナル（PowerShell）で行います。

1. **Git for Windows を入れる。** Claude Code は Windows では Git Bash でコマンドを動かします。`git --version` が通れば済んでいます。
2. **Claude Code を入れる。** 次のどちらかです。

   ```powershell
   irm https://claude.ai/install.ps1 | iex
   ```

   Node.js 18 以上があれば npm でも入ります。

   ```powershell
   npm install -g @anthropic-ai/claude-code
   ```

3. **確かめる。** 新しいターミナルを開いて実行します。

   ```powershell
   claude --version
   ```

   ```powershell
   claude doctor
   ```

4. **ログインする。** リポジトリの一番上で `claude` を起動し、`/login` で Claude のアカウント（Pro / Max）を選びます。
   - **API キーは使いません。** 環境変数 `ANTHROPIC_API_KEY` があると、そちらで従量課金になります。入っていたら外します。

     ```powershell
     Remove-Item Env:ANTHROPIC_API_KEY -ErrorAction SilentlyContinue
     ```

5. **GitHub CLI を確かめる。** PR と Release の取得に使います。

   ```powershell
   gh auth status
   ```

   前回は Issue の作成が `403` で拒否されました。今回の記録は PR で出すので、Issue の権限は要りません。

### 権限の設定（任意）

確認の質問を減らすため、リポジトリの `.claude/settings.local.json` に次を置きます。このファイルは `.gitignore` 済みで、コミットされません。

```json
{
  "permissions": {
    "allow": [
      "Bash(git status:*)",
      "Bash(git log:*)",
      "Bash(git diff:*)",
      "Bash(git fetch:*)",
      "Bash(git switch:*)",
      "Bash(git add:*)",
      "Bash(git commit:*)",
      "Bash(git push:*)",
      "Bash(gh run:*)",
      "Bash(gh workflow:*)",
      "Bash(gh pr create:*)",
      "Bash(pnpm:*)",
      "Bash(cargo:*)",
      "Bash(powershell.exe -NoProfile -Command Get-*)"
    ],
    "deny": [
      "Bash(git push --force:*)",
      "Bash(git push origin main:*)",
      "Bash(git reset --hard:*)"
    ]
  }
}
```

起動は次のようにします。ファイルの編集は確認なしで、それ以外のコマンドは確認します。

```powershell
claude --permission-mode acceptEdits
```

## 2. 再試験の前に用意するもの

- **current-main の持ち運び版。** 機能の再試験に使います。作り方は `cursor-windows-test-instructions.md` と `distribution.md` の「インストール不要版」です。ビルドは前回と同じく 30 分以上かかります。
- **Release の成果物（main で手動実行したもの）。** かな漢字表の確認に使います。

  ```powershell
  gh workflow run release.yml --ref main
  ```

  権限が無く拒否されたら、人が GitHub の Actions 画面で「Release」→「Run workflow」を main で実行します。終わったら成果物を取得します。

  ```powershell
  gh run list --workflow release.yml --limit 1
  ```

  ```powershell
  gh run download <run-id> --dir D:\DX\verify-win-retest\release
  ```

- **画面の操作。** ミニウィンドウ、閉じるときの確認、復旧の画面は、クリックしないと確かめられません。CLI はクリックできないので、次のどちらかにします。
  - 人が操作し、Claude Code にはスクリーンショットのパスを渡して判定させる。
  - 前回のように WebView2 のデバッグ接続（CDP）で画面の中身を読む。

## 3. Claude Code に渡す指示文

`claude` を起動したら、次をそのまま貼ります。

```text
Windows 実機の再試験をします。製品コードは変えないでください。

1. git fetch origin main をして、origin/main の最新コミットを対象にする。作業ツリーが clean か確かめる。
2. docs/cursor-remaining-verification-2026-12-19.md を読む。とくに §4 の「セッション（2026-12-19 02:10–06:52 JST）」と、
   「是正と再試験の依頼」の表。再試験するのはその表の 7 件だけ:
   WIN-DEVICE-04（未保存の表示と閉じる確認）、ED-DEVICE-13（編集者名の欄）、WIN-DEVICE-01（ミニウィンドウ）、
   DIST-DEVICE-01/04（Release のかな漢字表）、AUD-DEVICE-04（復旧の音声）、AUD-DEVICE-01/05（タイムラインの長さとコアの応答）。
3. 前回と同じ PC・同じ音声デバイスで試す。機能は current-main の持ち運び版、DIST は main で手動実行した Release の
   NSIS と持ち運び ZIP。どのビルドかを SHA-256 で記録する。
4. 画面の操作が要る手順は、操作する内容を私に一つずつ示して待つ。私が操作してスクリーンショットのパスを返すので、
   それを見て判定する。CDP で読めるところは CDP で確かめてよい。
5. コアの応答（AUD-DEVICE-01/05）は次の 3 つを別々に試す。止まったら、時刻・直前の操作・
   アプリのログ（持ち運び版は exe の隣の data\logs\desktop-asr.log、インストール版は
   %LOCALAPPDATA%\app.desktop-asr.desktop\logs\desktop-asr.log）の末尾を記録する:
   a) マイクで 30 分以上録音して停止  b) PC の音で約 70 秒録音して停止し、すぐ設定の音声入力を開く
   c) 録音中にアプリを強制終了 → 再起動 → 復旧して開く
6. 結果は docs/cursor-remaining-verification-2026-12-19.md の §4 に新しいセッションとして追記する。
   前のセッションの表は書き換えない。列は前と同じ（試験 ID・結果・対象コミット・環境・証跡・備考）。
   FAIL は再現・期待・実測・対象コミットを書く。スクリーンショットはリポジトリに入れない（パスだけ書く）。
7. ブランチ cursor/windows-retest-20261219 にコミットして push し、PR を作る。main へ直接 push しない。
   force push しない。
8. 最後に、7 件それぞれの PASS / FAIL / BLOCKED を一覧で報告する。
```

## 4. 終わったら

- PR の URL を Claude（こちらのセッション）に渡してください。記録を確かめ、残った FAIL を直します。
- コアがまだ止まる場合は、止まった時刻と操作がいちばん大事な手がかりです。必ず残してください。
