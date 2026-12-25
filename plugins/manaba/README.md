# yadori-plugin-manaba

[Yadori](https://github.com/kurosiko/yadori) 向けの **複数 manaba サイト対応** WASM Component（`wasm32-wasip2`）プラグインです（[ADR-0010](https://github.com/kurosiko/yadori/blob/develop/docs/adr/0010-external-plugin-repositories.md)）。

## 特徴（`v0.1.0`）

- **最大 4 つの manaba サイトを 1 プラグインで統合**（`primary`、`site_2`、`site_3`、`site_4`）
  - サイトごとに独立した `base_url`、`alias`、`ct_path`（未指定時は `ct`）、および書き込み専用 `secrets` スロットを保持
  - 既存の単一サイト設定（`base_url` のみ）とも互換
- **28 ツール**（読み取り 18 / 書き込み 10）
  - すべての manaba ツールは任意の `site` 引数（エイリアスまたは `primary` / `site_1` / `site_2` / `site_3` / `site_4`）を受け付けます。省略時は `default_site`（未指定なら先頭の設定済みサイト）を使います。
- **純 Rust HTML パーサ・CookieJar・安全リダイレクト・Multipart 対応**（追加クレート依存なし）
  - `yadori-plugin-sdk`、`serde`、`serde_json` の 3 依存のみで構成
  - 同一ホスト HTTPS リダイレクトのみ追跡（最大 5 ホップ）。別ホストへ Cookie を絶対に転送しません。
- **Cookie + パスワード併用時の自動再ログイン**（`yadori-plugin-sdk::auth`）
  - セッション失効（HTTP 401/403、ログイン/IdP へのリダイレクト、ログインフォーム HTML）を検知し、対象スロットに `username` / `password` が設定されている場合はメモリ上でのみ 1 回だけ再ログインしてリトライ
  - 書き込み系ツールは処理実行前のフォーム取得（GET）で失効を検知した場合のみリトライし、最終 POST の非認証エラーでは絶対にリトライしません（二重提出防止）

## ツール一覧（全 28 ツール）

### 読み取り（18 ツール・`default_policy: allow`）

| ツール名 | タイトル | 概要 |
|---|---|---|
| `list_sites` | 登録済みサイトの一覧 | 設定済みサイトの `slot` / `alias` / `host` / `is_default` / `auth_mode` をローカル完結で返却（秘密情報・URL パス非公開） |
| `get_user_info` | ユーザー情報の確認 | マイページから氏名・ユーザー ID・所属等を取得 |
| `list_courses` | 履修中のコース一覧 | 履修コース一覧（ID・科目名・学期・曜限・担当教員）を取得 |
| `list_unsubmitted_tasks` | 未提出課題の一覧 | ホーム画面の未提出レポート・小テスト・アンケート一覧を取得 |
| `get_course_overview` | コース概要の確認 | コースのニュース・コンテンツ・課題・スレッド概要を取得 |
| `list_news` | コースニュース一覧 | 指定コースのニュース一覧を取得 |
| `get_news_detail` | コースニュースの詳細 | 指定ニュースの本文・日付・添付リンクを取得 |
| `list_course_contents` | コースコンテンツ一覧 | コースコンテンツページ一覧を取得 |
| `get_content_page` | コンテンツページの表示 | コンテンツページ本文・リンクを取得 |
| `list_reports` | レポート一覧 | 指定コースのレポート一覧・期限・状態を取得 |
| `get_report_detail` | レポートの詳細と提出状況 | レポートの説明・提出状況・添付・フォーム情報を取得 |
| `list_quizzes` | 小テスト一覧 | 指定コースの小テスト一覧を取得 |
| `get_quiz_detail` | 小テストの詳細と設問 | 小テストの説明・設問・選択肢・フォーム情報を取得 |
| `list_surveys` | アンケート一覧 | 指定コースのアンケート一覧を取得 |
| `get_survey_detail` | アンケートの詳細と設問 | アンケートの説明・設問・選択肢・フォーム情報を取得 |
| `list_threads` | スレッド一覧 | コースの掲示板スレッド一覧を取得 |
| `get_thread_detail` | スレッドの詳細と返信 | スレッドの投稿・返信一覧と返信フォーム情報を取得 |
| `get_grades` | コースの成績確認 | コースの成績一覧・テーブルを取得 |

### 書き込み・提出（10 ツール・`default_policy: ask`）

| ツール名 | タイトル | 破壊的操作 | 概要 |
|---|---|---|---|
| `save_report_draft` | レポートの下書きを保存 | いいえ | テキストをレポートの下書きとして保存 |
| `submit_report` | レポートを提出 | はい | テキストおよび任意の Base64 添付ファイル（`multipart/form-data`）を送信し、hidden フィールドと確認画面を自動処理 |
| `upload_report_file` | レポートの添付ファイルをアップロード | いいえ | Base64 ファイルをレポートへ添付アップロード |
| `cancel_report_submission` | レポート提出を取り消す | はい | 提出済みレポートの提出取り消しを実行（確認画面対応） |
| `start_quiz` | 小テストを開始 | いいえ | 小テストの受験を開始して設問画面を取得 |
| `submit_quiz` | 小テストの解答を提出 | はい | 小テストの解答を送信し、確認画面を自動処理 |
| `submit_survey` | アンケートの回答を提出 | はい | アンケートの回答を送信し、確認画面を自動処理 |
| `create_thread` | 新規スレッドを作成 | いいえ | 掲示板に新しいスレッドを作成 |
| `reply_thread` | スレッドに返信を投稿 | いいえ | 既存スレッドに返信を投稿 |
| `submit_attendance` | 出席コードを送信 | はい | コースの出席確認コードを送信 |

## 認証方法・SSO 時の Cookie 取得手順

本プラグインは 3 つの認証モードに対応しています（サイトごとに独立設定）。

1. **セッション Cookie のみ（`cookie`）**: Shibboleth / SAML / MFA などの大学 SSO 環境で推奨。
   - ブラウザで manaba にログイン後、DevTools（開発者ツール）の **Network** タブを開き、manaba のページリクエストを選択します。
   - **Request Headers** の `Cookie` の値（`sessionid=...` または `Cookie` ヘッダー全体）をコピーし、Yadori の Secrets（`manaba_session_cookie` など）に貼り付けます。
   - 注意: SSO セッションは一定時間で失効するため、期限切れ時は Cookie を再登録してください。
2. **ユーザー名・パスワードのみ（`password`）**: manaba 直接ログイン（`/{ct}/login`）が可能な環境向け。
   - `manaba_username` と `manaba_password` を設定すると、GET で hidden フィールドを取得した上でログイン POST を実行し、メモリ上の CookieJar でセッションを維持します。
3. **Cookie + パスワード併用（`cookie+password`）**: まず保存済み Cookie を使い、失効を検知した場合のみメモリ上で 1 回だけ直接ログインし直します。

> [!WARNING]
> セッション Cookie やパスワードは絶対に Git リポジトリやチャットログに貼り付けないでください。

## ビルド・署名・パッケージ化

### 前提

- Rust（`rustup target add wasm32-wasip2`）
- `yadori` CLI（`cargo run -p yadori-cli -- ...` でも可）
- 署名鍵（初回のみ `yadori keygen dev.key`、**git 管理外**）

### パッケージ作成

`scripts/pack.sh` は一時ディレクトリ内で `manifest.json` の `permissions.network` だけを差し替えて署名・検査します（実ドメインをリポジトリに書き込みません）。`--host` は最低 1 回必須です。

```bash
./scripts/pack.sh \
  --host manaba-a.example.edu \
  --host manaba-b.example.edu \
  --key /path/to/manaba-dev.key \
  --out ./manaba.yadori
```

すでにビルド済みの `.wasm` を使う場合は `--skip-build` または `--wasm <path>` を指定できます。開発・ドライラン時のみ `--allow-unsigned` が利用できます。

> [!IMPORTANT]
> 更新版を作るときは**同じ署名鍵**を使ってください。鍵が変わると端末側の TOFU 検査で警告が出ます。

## Yadori への導入と設定

1. `manaba.yadori` を端末へ配置します（例: `adb push manaba.yadori /sdcard/Download/manaba.yadori`）。
2. Yadori の **Plugins** → **Install / Update (.yadori)** から選択し、Network / Storage 権限と発行者指紋を確認して **Install** をタップします。
3. **Configuration** でサイト 1 の `base_url`（HTTPS 必須）、必要に応じて `site_label`・`ct_path`（既定 `"ct"`）・`default_site`、および `site_2`〜`site_4` を設定します。
4. **Secrets** で同じスロット番号の `*_manaba_session_cookie`、または `*_manaba_username` と `*_manaba_password` を登録します。
5. `manaba__list_sites` で登録状態（`auth_mode` など）を確認し、`manaba__get_user_info` で接続確認を行います。

## AI クライアントからの呼び出し例

- 登録サイト確認: `manaba__list_sites({})`
- 別サイトの未提出課題一覧: `manaba__list_unsubmitted_tasks({ "site": "grad", "kind": "report" })`
- レポート詳細確認: `manaba__get_report_detail({ "course_id": "12345", "report_id": "67890" })`
- 添付付きレポート提出:
  ```json
  {
    "course_id": "12345",
    "report_id": "67890",
    "text": "第3回レポート本文です。",
    "filename": "report3.pdf",
    "filecontent_base64": "JVBERi0xLjQK...",
    "confirm": true
  }
  ```

## テスト

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target wasm32-wasip2
printf '\0asm\015\0\001\0' | cmp -n 8 - target/wasm32-wasip2/release/manaba.wasm
```

## セキュリティ

- Cookie・ユーザー名・パスワードはプラグイン KV（非暗号化 BLOB）へ保存せず、エラー文・ログ・`list_sites` 応答にも含めません。
- `base_url` は `https://` のみ許可し、空白・`@`・`?`・`#` を含む URL を拒否します。
- `ct_path` および各種 ID 引数はパス走査（`..` など）やスキーム・クエリ文字を拒否します。
- リダイレクトは同一ホスト HTTPS のみ最大 5 ホップまで追跡し、別ホストへ Cookie を転送しません。
- 書き込みツールは最終 POST 送信後の非認証エラーや二重送信を招く応答で自動リトライしません。
- `permissions.network` に登録された HTTPS ホスト以外への通信は Yadori の Egress Guard で遮断されます。
- `notifications` は未使用のため無効（`false`）とし、`yadori_plugin_sdk::notify` は使用しません。
