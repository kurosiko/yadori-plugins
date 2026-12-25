# yadori-plugin-classroom

[Yadori](https://github.com/kurosiko/yadori) 向けの **Google Classroom（最大 4 アカウント対応）** WASM Component（`wasm32-wasip2`）プラグインです（[ADR-0010](https://github.com/kurosiko/yadori/blob/develop/docs/adr/0010-external-plugin-repositories.md)）。

## 特徴（`v0.1.0`）

- **設定不要で即利用可能な既定エンドポイント**
  - 空設定 `{}` のままでも `primary` スロットが公式 Google Classroom API（`https://classroom.googleapis.com`）と OAuth2 トークンエンドポイント（`https://oauth2.googleapis.com/token`）へ自動解決されます
  - `manifest.json` に両ホストが組み込まれているため、通常のパッケージ化で `--host` 指定は不要です（社内プロキシ等を使う場合のみ追加指定できます）
- **最大 4 つの Google アカウントを 1 プラグインで統合**（`primary`、`site_2`、`site_3`、`site_4`）
  - アカウントごとに独立した `alias`、`account_email`、任意の `base_url` / `token_url`、および書き込み専用 `secrets` スロットを保持
  - すべての Google Classroom ツールは任意の `site` 引数（呼び名、または `primary` / `site_1` / `site_2` / `site_3` / `site_4`）を受け付けます。省略時は `default_site`（未指定なら先頭の設定済みアカウント）を使います
- **26 ツール**（読み取り 16 / 書き込み 10）
  - 読み取りツールは `default_policy: "allow"`、書き込みツールは `default_policy: "ask"`（`turn_in_submission`、`reclaim_submission`、`return_submission`、`accept_invitation` は `destructiveHint: true`）
- **OAuth2 アクセストークン期限切れ時の自動更新**（`yadori-plugin-sdk::auth`）
  - HTTP `401`（認証レイヤでの事前拒否）時に、同一スロットの `refresh_token` / `client_id` / `client_secret` を使ってメモリ上でのみ `POST {token_url}` を実行し、1 回だけリトライします
  - `access_token` を空にし、`refresh_token` / `client_id` / `client_secret` だけを設定して起動することも可能です
  - `401` 以外のエラー（`400` / `403` / `404` / `429` / `5xx` など）では書き込みツールを再試行せず、二重実行を防止します

## 26 ツール一覧

### 読み取り（16 ツール・`default_policy: allow`）

| ツール名 | タイトル | 内容 |
|---|---|---|
| `list_sites` | 登録済みアカウントの一覧 | 設定済みアカウントの `slot`・`alias`・`host`・`account_email`・`is_default`・`auth_mode` をローカル完結で返却（秘密情報・URL パス非公開） |
| `get_user_profile` | ユーザープロフィールの確認 | `GET /v1/userProfiles/{userId}`（省略時 `me`） |
| `list_courses` | コース一覧 | `GET /v1/courses` |
| `get_course` | コース詳細の確認 | `GET /v1/courses/{courseId}` |
| `list_topics` | トピック一覧 | `GET /v1/courses/{courseId}/topics` |
| `list_announcements` | お知らせ一覧 | `GET /v1/courses/{courseId}/announcements` |
| `list_course_materials` | 教材一覧 | `GET /v1/courses/{courseId}/courseWorkMaterials` |
| `get_course_material` | 教材詳細の確認 | `GET /v1/courses/{courseId}/courseWorkMaterials/{id}` |
| `list_coursework` | 課題一覧 | `GET /v1/courses/{courseId}/courseWork` |
| `get_coursework` | 課題詳細の確認 | `GET /v1/courses/{courseId}/courseWork/{id}` |
| `list_submissions` | 提出物一覧 | `GET /v1/courses/{courseId}/courseWork/{courseWorkId}/studentSubmissions`（`coursework_id: "-"` で全課題横断に対応） |
| `get_submission` | 提出物詳細の確認 | `GET /v1/courses/{courseId}/courseWork/{courseWorkId}/studentSubmissions/{id}` |
| `list_grades` | 成績一覧 | `courseWork` の `maxPoints` と `courseWork/-/studentSubmissions` の成績を集計・結合 |
| `list_teachers` | 教師一覧 | `GET /v1/courses/{courseId}/teachers` |
| `list_students` | 生徒一覧 | `GET /v1/courses/{courseId}/students` |
| `list_invitations` | 招待一覧 | `GET /v1/invitations` |

### 書き込み（10 ツール・`default_policy: ask`）

| ツール名 | タイトル | 破壊的操作 | 内容 |
|---|---|---|---|
| `turn_in_submission` | 提出物を提出 | はい | `POST .../studentSubmissions/{id}:turnIn` |
| `reclaim_submission` | 提出物を取り下げ | はい | `POST .../studentSubmissions/{id}:reclaim` |
| `modify_submission_attachments` | 提出物の添付ファイルを編集 | いいえ | `POST .../studentSubmissions/{id}:modifyAttachments`（`link` / `driveFile` / `youTubeVideo` / `form`） |
| `patch_submission_grade` | 提出物の採点を更新 | いいえ | `PATCH .../studentSubmissions/{id}?updateMask=...`（`assignedGrade` / `draftGrade`） |
| `return_submission` | 提出物を返却 | はい | `POST .../studentSubmissions/{id}:return` |
| `create_announcement` | お知らせを作成 | いいえ | `POST /v1/courses/{courseId}/announcements` |
| `create_coursework` | 課題を作成 | いいえ | `POST /v1/courses/{courseId}/courseWork` |
| `create_course_material` | 教材を作成 | いいえ | `POST /v1/courses/{courseId}/courseWorkMaterials` |
| `create_topic` | トピックを作成 | いいえ | `POST /v1/courses/{courseId}/topics` |
| `accept_invitation` | 招待を承諾 | はい | `POST /v1/invitations/{id}:accept` |

## Google OAuth2 認証・トークン取得手順

1. [Google Cloud Console](https://console.cloud.google.com/) でプロジェクトを作成し、**Google Classroom API** を有効化します。
2. **OAuth 同意画面** を設定します。利用するツールに応じて必要なスコープを追加してください（例: 閲覧のみなら `readonly` 系、提出や作成を行う場合は対応する書き込みスコープ）。
   - `https://www.googleapis.com/auth/classroom.courses.readonly`
   - `https://www.googleapis.com/auth/classroom.topics.readonly` / `https://www.googleapis.com/auth/classroom.topics`
   - `https://www.googleapis.com/auth/classroom.announcements.readonly` / `https://www.googleapis.com/auth/classroom.announcements`
   - `https://www.googleapis.com/auth/classroom.courseworkmaterials.readonly` / `https://www.googleapis.com/auth/classroom.courseworkmaterials`
   - `https://www.googleapis.com/auth/classroom.coursework.me.readonly` / `https://www.googleapis.com/auth/classroom.coursework.me`
   - `https://www.googleapis.com/auth/classroom.coursework.students.readonly` / `https://www.googleapis.com/auth/classroom.coursework.students`
   - `https://www.googleapis.com/auth/classroom.rosters.readonly`
   - `https://www.googleapis.com/auth/classroom.profile.emails`（メールアドレス参照が必要な場合）
3. **認証情報 → OAuth クライアント ID**（デスクトップアプリ等）を作成し、`client_id` と `client_secret` を控えます。
4. 認可コードフロー（`access_type=offline`、`prompt=consent`）で同意を行い、トークンエンドポイント（`https://oauth2.googleapis.com/token`）から `access_token` および `refresh_token` を取得します。
5. Yadori の **Secrets** にアカウントごとのスロットへ登録します。
   - アカウント 1: `classroom_access_token`, `classroom_refresh_token`, `classroom_client_id`, `classroom_client_secret`
   - アカウント 2〜4: `site_{2,3,4}_classroom_{access_token,refresh_token,client_id,client_secret}`
   - 短期の `access_token` だけでも動作しますが、`refresh_token` / `client_id` / `client_secret` を登録しておくと期限切れ時に自動で再取得されます。

## ビルド・署名・パッケージ化

### 前提

- Rust（`rustup target add wasm32-wasip2`）
- `yadori` CLI
- 署名鍵（初回のみ `yadori keygen classroom-dev.key`、**git 管理外**）

### パッケージ作成

`manifest.json` に `classroom.googleapis.com` と `oauth2.googleapis.com` が組み込まれているため、`--host` は省略できます。カスタムプロキシを使う場合のみ `--host` を追加します（既存ホストと重複しません）。

```bash
# 標準（組み込みの Google 公式ホストを使用）
./scripts/pack.sh \
  --key /path/to/classroom-dev.key \
  --out ./classroom.yadori

# 追加の HTTPS ホストを許可する場合（複数指定可）
./scripts/pack.sh \
  --host classroom-proxy.example.edu \
  --key /path/to/classroom-dev.key \
  --out ./classroom.yadori
```

> [!IMPORTANT]
> 更新版を作るときは**同じ署名鍵**を使ってください。鍵が変わると端末側の TOFU 検査で警告が出ます。

## Yadori への導入と設定

1. `classroom.yadori` を端末へ配置します（例: `adb push classroom.yadori /sdcard/Download/classroom.yadori`）。
2. Yadori の **Plugins** → **Install / Update (.yadori)** から選択し、Network（`classroom.googleapis.com`, `oauth2.googleapis.com`）/ Storage 権限と発行者指紋を確認して **Install** をタップします。
3. **Configuration** では空欄（`{}`）のままでもアカウント 1（`primary`）が使えます。必要に応じて `site_label`（例: `university`）や `account_email` を設定します。
4. 2 つ目以降のアカウントを使う場合は `site_2`〜`site_4` に `alias` や `account_email` を入力します（`base_url` / `token_url` は省略可能で公式 URL が使われます）。
5. **Secrets** に各アカウントスロットのトークン / クライアント情報を登録します。普段使うアカウントを切り替える場合は `default_site` に呼び名またはスロット名を指定します。

## AI クライアント呼び出し例

- まず `classroom__list_sites` で登録済みアカウントの `slot`・`alias`・`host`・`account_email`・`auth_mode` を確認します。
- アカウントを指定してプロフィールを確認する例:
  `classroom__get_user_profile({ "site": "university" })`
- コース全体の提出物を横断取得する例:
  `classroom__list_submissions({ "course_id": "1234567890", "coursework_id": "-" })`
- コースの成績を集計する例:
  `classroom__list_grades({ "course_id": "1234567890", "user_id": "me" })`
- 提出物にリンクを添付してから提出する例（どちらも `ask` ポリシーでユーザー確認が入ります）:
  `classroom__modify_submission_attachments({ "course_id": "1234567890", "coursework_id": "987654321", "submission_id": "SUB_ID", "add_attachments": [{ "link": { "url": "https://example.com/report" } }] })`
  `classroom__turn_in_submission({ "course_id": "1234567890", "coursework_id": "987654321", "submission_id": "SUB_ID" })`

## テスト

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target wasm32-wasip2
printf '\0asm\015\0\001\0' | cmp -n 8 - target/wasm32-wasip2/release/classroom.wasm
```

GitHub Actions（`.github/workflows/ci.yml`）は `push`（`main`）・`pull_request`・`workflow_dispatch` でバージョン一致確認・`pack.sh` 構文検査・フォーマット・Clippy・ユニットテスト・WASM Component ビルド・8 バイトヘッダー検証を実行します。

## セキュリティ

- `access_token`・`refresh_token`・`client_secret` はプラグイン KV（非暗号化 BLOB）へ保存せず、すべてのトランスポートエラーおよび API エラーメッセージからマスクします。
- `list_sites` は HTTP 通信を一切行わず、秘密情報や URL パスを返しません。
- `base_url` / `token_url` は `https://` スキームのみ許可し、空白・`@`・`?`・`#` を含む URL を拒否します。
- `permissions.network` に登録された HTTPS ホスト以外への通信は Yadori の Egress Guard で遮断されます。
- `notifications` は未使用のため無効（`false`）とし、`yadori_plugin_sdk::notify` は import しません。
