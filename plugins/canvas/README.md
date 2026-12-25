# yadori-plugin-canvas

[Yadori](https://github.com/kurosiko/yadori) 向けの **複数 Canvas LMS サイト対応** WASM Component（`wasm32-wasip2`）プラグインです（[ADR-0010](https://github.com/kurosiko/yadori/blob/develop/docs/adr/0010-external-plugin-repositories.md)）。

## 特徴（`v0.1.0`）

- **最大 4 つの Canvas LMS サイトを 1 プラグインで統合**（`primary`、`site_2`、`site_3`、`site_4`）
  - サイトごとに独立した `base_url`、`alias`、および書き込み専用 `secrets` スロットを保持
  - すべての Canvas ツールは任意の `site` 引数（エイリアスまたは `primary` / `site_1` / `site_2` / `site_3` / `site_4`）を受け付けます。省略時は `default_site`（未指定なら先頭の設定済みサイト）を使います。
- **28 ツール**（読み取り 18 / 書き込み 10）
  - **サイト一覧（読み取り・ローカル完結）**: `list_sites`（秘密情報・URL パス非公開、HTTP 通信なし）
  - **読み取り 17（`default_policy: allow`）**:
    ユーザー・履修・予定・教材・課題・成績・小テスト・お知らせ・ディスカッションを Canvas REST API v1 で取得
  - **書き込み 10（`default_policy: ask`）**:
    課題提出、3 段階ファイルアップロード、コメント投稿、小テスト受験操作、ディスカッション投稿・返信、プランナーメモ作成、メッセージ送信
- **OAuth2 リフレッシュトークンによる自動復旧**（`yadori-plugin-sdk::auth`）
  - 対象スロットの `*_canvas_token` が HTTP 401（`PreDispatchTokenRejected`）で拒否された場合、同スロットに `refresh_token`・`client_id`・`client_secret` が揃っていれば、メモリ上でのみ `POST {base_url}/login/oauth2/token` を呼び出し 1 回だけリトライ
  - 401 以外のエラーでは書き込みツールをリトライせず、二重送信を防止

## ツール一覧（28 ツール）

### 読み取り（18 ツール・`default_policy: allow`）

| ツール名 | タイトル | 主な用途・エンドポイント |
|---|---|---|
| `list_sites` | 登録済みサイトの一覧 | 設定済みサイトの `slot`・`alias`・`host`・`is_default`・`auth_mode`（ローカル完結） |
| `get_user_profile` | ユーザープロフィールの取得 | `GET /api/v1/users/{user_id}/profile` |
| `list_courses` | 履修中のコース一覧 | `GET /api/v1/courses` |
| `get_todo_items` | ToDo 一覧 | `GET /api/v1/users/self/todo` |
| `list_planner_items` | プランナー項目一覧 | `GET /api/v1/planner/items` |
| `list_modules` | コースモジュール一覧 | `GET /api/v1/courses/{course_id}/modules` |
| `list_module_items` | モジュール項目一覧 | `GET /api/v1/courses/{course_id}/modules/{module_id}/items` |
| `list_course_files` | コースファイル一覧 | `GET /api/v1/courses/{course_id}/files` |
| `list_pages` | コースページ一覧 | `GET /api/v1/courses/{course_id}/pages` |
| `get_page` | コースページの取得 | `GET /api/v1/courses/{course_id}/pages/{url_or_id}` |
| `list_assignments` | 課題一覧 | `GET /api/v1/courses/{course_id}/assignments` |
| `get_assignment_submission` | 課題提出状況の取得 | `GET /api/v1/courses/{course_id}/assignments/{assignment_id}/submissions/{user_id}` |
| `get_grades` | コース成績の取得 | `GET /api/v1/courses/{course_id}/enrollments` および `students/submissions` |
| `list_quizzes` | 小テスト一覧 | `GET /api/v1/courses/{course_id}/quizzes` |
| `list_quiz_submissions` | 小テスト提出履歴一覧 | `GET /api/v1/courses/{course_id}/quizzes/{quiz_id}/submissions` |
| `list_announcements` | お知らせ一覧 | `GET /api/v1/announcements` |
| `list_discussions` | ディスカッション一覧 | `GET /api/v1/courses/{course_id}/discussion_topics` |
| `get_discussion_view` | ディスカッションスレッドの取得 | `GET /api/v1/courses/{course_id}/discussion_topics/{topic_id}/view` |

### 書き込み（10 ツール・`default_policy: ask`）

| ツール名 | タイトル | 破壊的操作 | 主な用途・エンドポイント |
|---|---|---|---|
| `submit_assignment` | 課題を提出 | はい | `POST /api/v1/courses/{course_id}/assignments/{assignment_id}/submissions`（`online_text_entry` / `online_url` / `online_upload` + 任意コメント） |
| `upload_submission_file` | 提出ファイルをアップロード | いいえ | Canvas 3 段階ファイルアップロード（Base64 入力） |
| `add_submission_comment` | 提出コメントを追加 | いいえ | `PUT /api/v1/courses/{course_id}/assignments/{assignment_id}/submissions/{user_id}` |
| `start_quiz_submission` | 小テスト受験を開始 | いいえ | `POST /api/v1/courses/{course_id}/quizzes/{quiz_id}/submissions` |
| `answer_quiz_questions` | 小テストの解答を保存 | いいえ | `POST /api/v1/quiz_submissions/{quiz_submission_id}/questions` |
| `complete_quiz_submission` | 小テストを完了して提出 | はい | `POST /api/v1/courses/{course_id}/quizzes/{quiz_id}/submissions/{submission_id}/complete` |
| `post_discussion_entry` | ディスカッションに投稿 | いいえ | `POST /api/v1/courses/{course_id}/discussion_topics/{topic_id}/entries` |
| `reply_discussion_entry` | ディスカッションに返信 | いいえ | `POST /api/v1/courses/{course_id}/discussion_topics/{topic_id}/entries/{entry_id}/replies` |
| `create_planner_note` | プランナーメモを作成 | いいえ | `POST /api/v1/planner_notes` |
| `send_conversation` | メッセージを送信 | はい | `POST /api/v1/conversations` |

## アクセストークン / OAuth2 設定手順

### 方法 1: パーソナルアクセストークン（手軽）

1. Canvas LMS にログインし、**アカウント → 設定 → 承認された統合（Approved Integrations）** から **+ 新しいアクセストークン** を作成します。
2. Yadori の **Secrets** で対象スロットの `canvas_token`（または `site_2_canvas_token` など）に登録します。

### 方法 2: OAuth2 リフレッシュトークン（自動更新）

トークン期限切れ時の自動再取得を利用する場合は、機関から発行された OAuth2 Developer Key の以下を同じスロットの **Secrets** に登録します。

| スロット | アクセストークン | リフレッシュトークン | クライアント ID | クライアントシークレット |
|---|---|---|---|---|
| サイト 1 (`primary`) | `canvas_token` | `canvas_refresh_token` | `canvas_client_id` | `canvas_client_secret` |
| サイト 2 (`site_2`) | `site_2_canvas_token` | `site_2_canvas_refresh_token` | `site_2_canvas_client_id` | `site_2_canvas_client_secret` |
| サイト 3 (`site_3`) | `site_3_canvas_token` | `site_3_canvas_refresh_token` | `site_3_canvas_client_id` | `site_3_canvas_client_secret` |
| サイト 4 (`site_4`) | `site_4_canvas_token` | `site_4_canvas_refresh_token` | `site_4_canvas_client_id` | `site_4_canvas_client_secret` |

## ファイルアップロード時の外部ホスト許可注意

> [!WARNING]
> `upload_submission_file` は Canvas 標準の 3 段階アップロードを行います。
> 1. `POST {base_url}/api/v1/courses/{course_id}/assignments/{assignment_id}/submissions/self/files`（アップロード先取得）
> 2. `POST {upload_url}`（`multipart/form-data`、Canvas の Bearer トークンは送信しません）
> 3. 301 / 302 / 303 リダイレクト時は `GET {Location}` で確定（`base_url` と同一オリジンの場合のみ Bearer トークンを付与）
>
> 多くの Canvas 環境ではステップ 2 の `upload_url` が外部オブジェクトストレージ（例: `*.s3.amazonaws.com` や機関専用ストレージドメイン）を指します。Yadori の Egress Guard により `permissions.network` にないホストへの通信は遮断されるため、ファイルアップロードを利用する場合はパッケージ化時に `--host` で外部アップロード先ホストも許可してください。

## ビルド・署名・パッケージ化

### 前提

- Rust（`rustup target add wasm32-wasip2`）
- `yadori` CLI（`cargo run -p yadori-cli -- ...` でも可）
- 署名鍵（初回のみ `yadori keygen dev.key`、**git 管理外**）

### パッケージ作成

`scripts/pack.sh` は一時ディレクトリ上で `manifest.json` の `permissions.network` だけを差し替えて署名・検査します（実ドメインをリポジトリに書き込まない）。`--host` は 1 つ以上必須です。

```bash
./scripts/pack.sh \
  --host canvas.your-university.example \
  --host canvas-uploads.s3.amazonaws.com \
  --key /path/to/canvas-dev.key \
  --out ./canvas.yadori
```

開発・ドライラン時は `--key` の代わりに `--allow-unsigned` を指定できます。ビルド済みの `.wasm` を再利用する場合は `--skip-build` または `--wasm <path>` を指定してください。

> [!IMPORTANT]
> 更新版を作るときは**同じ署名鍵**を使ってください。鍵が変わると端末側の TOFU 検査で警告が出ます。

## Yadori への導入と設定

1. `canvas.yadori` を端末へ配置します（例: `adb push canvas.yadori /sdcard/Download/canvas.yadori`）。
2. Yadori の **Plugins** → **Install / Update (.yadori)** から選択し、Network / Storage 権限と発行者指紋を確認して **Install** をタップします。
3. **Configuration** で `base_url`（サイト 1、`https://` 必須）と任意の `site_label`、必要に応じて `site_2`〜`site_4` と `default_site` を設定します。
4. **Secrets** で同じスロット番号の `*_canvas_token`（および必要なら OAuth2 の 3 項目）を登録します。
5. 接続確認には `canvas__list_sites` と `canvas__get_user_profile` を利用してください。

## AI クライアントからの呼び出し例

```text
# 登録済みサイト確認（秘密情報・URL パスは返らない）
canvas__list_sites({})

# 既定サイトのプロフィール取得
canvas__get_user_profile({})

# 別サイトを指定して履修中コースと課題を取得
canvas__list_courses({ "site": "lab", "enrollment_state": "active" })
canvas__list_assignments({ "site": "lab", "course_id": 12345, "bucket": "upcoming" })

# ファイルアップロード → 課題提出
canvas__upload_submission_file({
  "course_id": 12345,
  "assignment_id": 67890,
  "filename": "report.pdf",
  "content_type": "application/pdf",
  "filecontent_base64": "<BASE64>"
})
canvas__submit_assignment({
  "course_id": 12345,
  "assignment_id": 67890,
  "submission_type": "online_upload",
  "file_ids": [999],
  "comment": "提出します。"
})
```

## テスト

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target wasm32-wasip2
printf '\0asm\015\0\001\0' | cmp -n 8 - target/wasm32-wasip2/release/canvas.wasm
```

GitHub Actions（`.github/workflows/ci.yml`）は `push`（`main`）・`pull_request`・`workflow_dispatch` で上記チェックおよび `Cargo.toml` / `manifest.json` のバージョン一致検査・`scripts/pack.sh` の構文検査を実行します。

## セキュリティ

- トークン・リフレッシュトークン・クライアントシークレットはプラグイン KV へ保存せず、エラー文・ログ・`list_sites` 応答にも含めません（トランスポートエラーや API エラーに含まれる場合は `[REDACTED]` に置換）。
- `base_url` は `https://` のみを許可し、空白・制御文字・`@`・`?`・`#` を拒否します。
- 3 段階ファイルアップロードのステップ 2 では外部 `upload_url` へ Bearer トークンを送らず、ステップ 3 のリダイレクト追跡でも `base_url` と同一オリジン（`https`・ホスト・ポート一致）の場合のみ Bearer トークンを付与します。
- `permissions.network` に登録された HTTPS ホスト以外への通信は Yadori の Egress Guard で遮断されます。
- `notifications` は未使用のため無効（`false`）とし、`yadori_plugin_sdk::notify` は使用しません。
