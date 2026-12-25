# yadori-plugin-blackboard

[Yadori](https://github.com/kurosiko/yadori) 向けの **複数 Blackboard Learn サイト対応** WASM Component（`wasm32-wasip2`）プラグインです。

## 特徴（`v0.1.0`）

- **最大 4 つの Blackboard Learn サイトを 1 プラグインで統合**（`primary`、`site_2`、`site_3`、`site_4`）
  - サイトごとに独立した `base_url`、`alias`、および書き込み専用 `secrets` スロットを保持
  - 既存の単一サイト設定（`base_url` のみ）とも互換
- **26 ツール**（読み取り 17 / 書き込み 9）
  - すべての Blackboard API ツールは任意の `site` 引数（呼び名または `primary` / `site_1` / `site_2` / `site_3` / `site_4`）を受け付けます。省略時は `default_site`（未指定なら先頭の設定済みサイト）を使います。
- **OAuth2 トークンの自動取得・再取得**（`yadori-plugin-sdk::auth`）
  - 保存済みの `*_bb_access_token` を優先使用し、HTTP 401 が返った場合かつ同スロットに `client_id`・`client_secret` がある場合にメモリ上でのみ `POST /learn/api/public/v1/oauth2/token` を 1 回だけ呼んでリトライします。
  - `refresh_token` がある場合は `grant_type=refresh_token`、無い場合は `grant_type=client_credentials` を使用します。
  - 非 401 エラーでは書き込み系ツールを含めリトライしません。
- **外部クレート追加なし**
  - 依存関係は `yadori-plugin-sdk`、`serde`、`serde_json` の 3 つのみです。パーセントエンコード、クエリ文字列生成、Base64 エンコード/デコード、`multipart/form-data` 組み立てを純 Rust で実装しています。

## 26 ツール一覧

### 読み取りツール（17・`default_policy: allow`）

| ツール名 | タイトル | Blackboard Learn Public REST API |
|---|---|---|
| `list_sites` | 登録済みサイトの一覧 | ローカル完結（HTTP 通信なし・秘密情報と URL パス非公開） |
| `get_current_user` | 現在のユーザー情報 | `GET /learn/api/public/v1/users/me` |
| `list_courses` | 履修中のコース一覧 | `GET /learn/api/public/v1/users/{user_id}/courses` |
| `get_course` | コース情報の取得 | `GET /learn/api/public/v3/courses/{course_id}` |
| `list_course_contents` | コースコンテンツ一覧 | `GET /learn/api/public/v1/courses/{course_id}/contents`（`content_id` 指定時は `/children`） |
| `get_content_detail` | コンテンツ詳細の取得 | `GET /learn/api/public/v1/courses/{course_id}/contents/{content_id}` |
| `list_content_attachments` | コンテンツ添付ファイル一覧 | `GET /learn/api/public/v1/courses/{course_id}/contents/{content_id}/attachments` |
| `list_gradebook_columns` | 評定項目一覧 | `GET /learn/api/public/v2/courses/{course_id}/gradebook/columns` |
| `get_gradebook_column` | 評定項目の詳細 | `GET /learn/api/public/v2/courses/{course_id}/gradebook/columns/{column_id}` |
| `list_attempts` | 課題提出・試行一覧 | `GET /learn/api/public/v2/courses/{course_id}/gradebook/columns/{column_id}/attempts` |
| `get_attempt` | 課題提出・試行の詳細 | `GET /learn/api/public/v2/courses/{course_id}/gradebook/columns/{column_id}/attempts/{attempt_id}` |
| `get_user_grades` | ユーザー成績の取得 | `GET /learn/api/public/v2/courses/{course_id}/gradebook/users/{user_id}` |
| `list_announcements` | お知らせ一覧 | `GET /learn/api/public/v1/announcements`（`course_id` 指定時は `/courses/{course_id}/announcements`） |
| `list_discussions` | ディスカッション一覧 | `GET /learn/api/public/v1/courses/{course_id}/discussions` |
| `list_discussion_messages` | ディスカッション投稿一覧 | `GET /learn/api/public/v1/courses/{course_id}/discussions/{discussion_id}/messages`（`message_id` 指定時は `/replies`） |
| `list_calendar_items` | カレンダー予定一覧 | `GET /learn/api/public/v1/calendars/items` |
| `list_course_members` | コース参加者一覧 | `GET /learn/api/public/v1/courses/{course_id}/users` |

### 書き込みツール（9・`default_policy: ask`）

| ツール名 | タイトル | 破壊的操作 | Blackboard Learn Public REST API |
|---|---|---|---|
| `create_attempt` | 課題提出（試行）の作成 | `true` | `POST /learn/api/public/v2/courses/{course_id}/gradebook/columns/{column_id}/attempts` |
| `update_attempt` | 課題提出（試行）の更新 | `false` | `PATCH /learn/api/public/v2/courses/{course_id}/gradebook/columns/{column_id}/attempts/{attempt_id}` |
| `upload_file` | ファイルのアップロード | `false` | `POST /learn/api/public/v1/uploads`（`multipart/form-data`） |
| `attach_attempt_file` | 提出へのファイル添付 | `false` | `POST /learn/api/public/v1/courses/{course_id}/gradebook/attempts/{attempt_id}/files` |
| `post_discussion_message` | ディスカッションへの投稿 | `false` | `POST /learn/api/public/v1/courses/{course_id}/discussions/{discussion_id}/messages` |
| `reply_discussion_message` | ディスカッション投稿への返信 | `false` | `POST /learn/api/public/v1/courses/{course_id}/discussions/{discussion_id}/messages/{message_id}/replies` |
| `create_announcement` | お知らせの作成 | `false` | `POST /learn/api/public/v1/announcements`（`course_id` 指定時は `/courses/{course_id}/announcements`） |
| `create_calendar_item` | カレンダー予定の作成 | `false` | `POST /learn/api/public/v1/calendars/items` |
| `create_course_content` | コースコンテンツの作成 | `false` | `POST /learn/api/public/v1/courses/{course_id}/contents`（`parent_id` 指定時は `/{parent_id}/children`） |

## OAuth2 認証・Client Credentials / Refresh Token 設定手順

Blackboard Learn の REST API は OAuth 2.0 Bearer トークンで認証します。各スロットには以下の 4 つの任意シークレット（全 16 件）を用意しています。

- サイト 1（`primary`）: `bb_access_token`, `bb_refresh_token`, `bb_client_id`, `bb_client_secret`
- サイト 2（`site_2`）: `site_2_bb_access_token`, `site_2_bb_refresh_token`, `site_2_bb_client_id`, `site_2_bb_client_secret`
- サイト 3（`site_3`）: `site_3_bb_access_token`, `site_3_bb_refresh_token`, `site_3_bb_client_id`, `site_3_bb_client_secret`
- サイト 4（`site_4`）: `site_4_bb_access_token`, `site_4_bb_refresh_token`, `site_4_bb_client_id`, `site_4_bb_client_secret`

### パターン 1: Client Credentials（アプリ連携・サービスアカウント向け）

1. Blackboard Developer Portal でアプリケーションを登録し、対象の Blackboard Learn 管理コンソールで **REST API Integrations** として有効化します。
2. 対象スロットの `*_bb_client_id` と `*_bb_client_secret` を登録します（`*_bb_access_token` は空欄でも初回呼び出し時に自動取得されます）。
3. プラグインは `Authorization: Basic Base64(client_id:client_secret)` と `grant_type=client_credentials` で `POST {base_url}/learn/api/public/v1/oauth2/token` を呼び出します。

### パターン 2: Refresh Token（ユーザー委任 OAuth2 向け）

1. 認可コードフロー等で取得した `access_token` と `refresh_token` に加え、`client_id`・`client_secret` を対象スロットに登録します。
2. `*_bb_access_token` が未設定または HTTP 401 で拒否された場合、`grant_type=refresh_token` と `refresh_token` を送信して新しいアクセストークンをメモリ上で取得し、1 回だけリトライします。

### パターン 3: アクセストークン単体（短期検証向け）

- `*_bb_access_token` のみ登録して利用できます。トークンが期限切れ（HTTP 401）になった場合は自動更新されないため、シークレットを更新してください。

## ビルド・署名・パッケージ化

### 前提

- Rust（`rustup target add wasm32-wasip2`）
- `yadori` CLI
- 署名鍵（初回のみ `yadori keygen dev.key`、**git 管理外**）

### パッケージ作成

`scripts/pack.sh` は `manifest.json` の `permissions.network` を一時領域で指定ホストへ差し替え、署名と `plugin inspect` 検証（`signed=True`・`warnings == []`）を行います。

```bash
./scripts/pack.sh \
  --host bb-a.example.edu \
  --host bb-b.example.edu \
  --key /path/to/blackboard-dev.key \
  --out ./blackboard.yadori
```

> [!IMPORTANT]
> 更新版を作成するときは**同じ署名鍵**を使用してください。鍵を変更すると端末側の TOFU 検査で警告が表示されます。

## Yadori への導入と設定

1. `blackboard.yadori` を端末に配置します（例: `adb push blackboard.yadori /sdcard/Download/blackboard.yadori`）。
2. Yadori の **Plugins** → **Install / Update (.yadori)** から選択し、Network / Storage 権限と発行者指紋を確認して **Install** をタップします。
3. **Configuration** でサイト 1 の `base_url`（`https://` 必須）と必要なら `site_label`・`default_site` を入力します。2〜4 サイト目は `site_2`〜`site_4` に登録します。
4. **Secrets** で同じスロットの OAuth2 認証情報（アクセストークン / リフレッシュトークン / クライアント ID / クライアントシークレット）を登録します。

## AI クライアント呼び出し例

- 設定済みサイトの確認:
  ```json
  blackboard__list_sites({})
  ```
- 既定サイトのユーザー情報取得:
  ```json
  blackboard__get_current_user({})
  ```
- 別サイトのコース一覧取得（`site` に呼び名または `site_2` 等を指定）:
  ```json
  blackboard__list_courses({ "site": "lab", "expand": "course" })
  ```
- コースコンテンツのサブフォルダ取得:
  ```json
  blackboard__list_course_contents({ "course_id": "_101_1", "content_id": "_202_1" })
  ```
- ファイルアップロードと課題提出への添付:
  ```json
  blackboard__upload_file({ "filename": "report.pdf", "filecontent_base64": "..." })
  blackboard__attach_attempt_file({ "course_id": "_101_1", "attempt_id": "_303_1", "upload_id": "upload-id-from-above" })
  ```

## テスト

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target wasm32-wasip2
printf '\0asm\015\0\001\0' | cmp -n 8 - target/wasm32-wasip2/release/blackboard.wasm
```

GitHub Actions（`.github/workflows/ci.yml`）は `push`（`main`）・`pull_request`・`workflow_dispatch` で上記の検査・テスト・WASM コンポーネントヘッダ検証を実行します。

## セキュリティ

- `access_token`・`refresh_token`・`client_secret` および実行時取得トークンはプラグイン KV（非暗号化 BLOB）へ保存しません。
- すべてのエラーメッセージからスロット内の全シークレットとアクティブトークンをマスク（`[REDACTED]`）し、応答ボディや URL をエラーへ含めません。
- `list_sites` は HTTP 通信を行わず、シークレットおよび URL パスを返しません。
- `base_url` は `https://` のみ許可し、空白・`@`・`?`・`#` を含む URL を拒否します。
- パスセグメントはトラバーサル文字列（`.`・`..`・空）を拒否し、すべてパーセントエンコードします。
- `permissions.network` に登録された HTTPS ホスト以外への通信は Yadori の Egress Guard で遮断されます。
- `notifications` は未使用のため無効（`false`）とし、`yadori_plugin_sdk::notify` は一切 import・呼び出ししません。
