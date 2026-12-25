# yadori-plugin-sakai

[Yadori](https://github.com/kurosiko/yadori) 向けの **Sakai（PandA / Hoppii / TACT など）対応** WASM Component（`wasm32-wasip2`）プラグインです（複数サイト対応）。

Sakai EntityBroker REST API（`{base_url}/direct/...`）を利用し、Shibboleth / CAS などの SSO 環境でもブラウザから取得した `JSESSIONID` セッション Cookie で動作します。直接ログインが可能な環境では `/direct/session` によるフォールバックにも対応します。

## 特徴（`v0.1.0`）

- **最大 4 つの Sakai サイトを 1 プラグインで統合**（`primary`、`site_2`、`site_3`、`site_4`）
  - サイトごとに独立した `base_url`、`alias`、および書き込み専用 `secrets` スロットを保持
  - `site_1` は `primary` の別名として利用可能（エイリアスは大文字・小文字を区別しない）
- **SSO Cookie 認証と `/direct/session` フォールバック**
  - `JSESSIONID=...` 単体または `Cookie` ヘッダー全体（複数の Cookie ペア）を受け付け
  - 直接ログインが有効な Sakai 環境では `POST /direct/session`（`_username` / `_password`）で `Set-Cookie` またはレスポンス本文のセッション ID をメモリ上でのみ取得
  - Cookie 期限切れ（HTTP 401 / 403）時に `username` / `password` が設定されていれば 1 回だけ再ログインしてリトライ（書き込み系ツールも事前認証拒否の 401 / 403 のみリトライし、二重送信を防止）
- **24 ツール**（読み取り 16 / 書き込み 8）
  - すべての Sakai API ツールは任意の `site` 引数を受け付けます。省略時は `default_site`（未指定なら先頭の設定済みサイト）を使います。
  - `list_sites` は HTTP 通信を一切行わず、秘密情報や URL パスを返しません。

## 24 ツール一覧

### 読み取りツール（16、`default_policy: allow`）

| ツール名 | タイトル | Sakai API エンドポイント / 動作 |
|---|---|---|
| `list_sites` | 登録済みサイトの一覧 | ローカルのみ（0 HTTP）。`slot` / `alias` / `host` / `is_default` / `auth_mode` |
| `get_session_info` | セッション情報の確認 | `GET /direct/session/current.json` |
| `list_courses` | 履修中の講義サイト一覧 | `GET /direct/site.json` |
| `get_course_detail` | 講義サイトの詳細 | `GET /direct/site/{site_id}.json` |
| `list_announcements` | お知らせ一覧 | `GET /direct/announcement/user.json` または `/site/{site_id}.json` |
| `list_assignments` | 課題一覧 | `GET /direct/assignment/my.json` または `/site/{site_id}.json` |
| `get_assignment_detail` | 課題の詳細 | `GET /direct/assignment/item/{assignment_id}.json` |
| `get_assignment_submission` | 課題の提出状況 | `GET /direct/assignment/submission/{assignment_id}.json` |
| `list_resources` | リソース（教材）一覧 | `GET /direct/content/my.json` または `/site/{site_id}.json` |
| `get_grades` | 成績の確認 | `GET /direct/gradebook/site/{site_id}.json` |
| `list_quizzes` | 小テスト一覧 | `GET /direct/sam_pub/context/{site_id}.json` |
| `get_quiz_detail` | 小テストの詳細 | `GET /direct/sam_pub/{quiz_id}.json` |
| `list_forums` | フォーラム一覧 | `GET /direct/forums/site/{site_id}.json` |
| `get_forum_topic` | フォーラムトピックの詳細 | `GET /direct/forums/topic/{topic_id}.json`（または `site_id` + `forum_id` 指定パス） |
| `list_calendar_events` | カレンダー予定一覧 | `GET /direct/calendar/my.json` または `/site/{site_id}.json` |
| `list_syllabus` | シラバス一覧 | `GET /direct/syllabus/site/{site_id}.json` |

### 書き込みツール（8、`default_policy: ask`）

| ツール名 | タイトル | 破壊的 | Sakai API エンドポイント |
|---|---|---|---|
| `save_assignment_draft` | 課題の下書きを保存 | いいえ | `POST /direct/assignment/submission`（`submission_id` 指定時は `PUT`） |
| `submit_assignment` | 課題を提出 | はい | `POST /direct/assignment/submission`（`submission_id` 指定時は `PUT`） |
| `upload_resource` | リソースファイルをアップロード | いいえ | `POST /direct/content/new`（`multipart/form-data`） |
| `post_forum_message` | フォーラムに投稿 | いいえ | `POST /direct/forums/message` |
| `create_announcement` | お知らせを作成 | いいえ | `POST /direct/announcement/new` |
| `create_calendar_event` | カレンダー予定を作成 | いいえ | `POST /direct/calendar/new` |
| `create_site_note` | サイトメモを作成 | いいえ | `POST /direct/site/{site_id}/note` |
| `mark_announcement_read` | お知らせを既読にする | いいえ | `POST /direct/announcement/{announcement_id}/read` |

## 認証設定（SSO Cookie の取得と直接ログイン）

### 1. PandA / Hoppii / TACT など Shibboleth・CAS SSO 環境（推奨）

多くの日本の大学向け Sakai は学内 SSO（Shibboleth / CAS / Microsoft Entra ID 等）を使うため、`/direct/session` でのユーザー名・パスワードログインが無効化されています。その場合はブラウザからセッション Cookie を取得して登録します。

1. PC のブラウザで対象の Sakai（例: PandA `https://panda.ecs.kyoto-u.ac.jp`、Hoppii `https://hoppii.hosei.ac.jp`、TACT など）に SSO ログインします。
2. 開発者ツール（`F12`）を開き、**Application**（Firefox は **ストレージ**）→ **Cookies** から対象ホストを選択します。
3. `JSESSIONID` の値をコピーし、`JSESSIONID=<値>` の形式で Yadori の **Secrets**（`sakai_session_cookie` または `site_N_sakai_session_cookie`）に保存します。
   - ロードバランサ用のセッション維持 Cookie（`SERVERID`、`AWSALB` など）も必要な環境では、Network タブで `/direct/session/current.json` リクエストの `Cookie` ヘッダー全体（例: `JSESSIONID=...; route=...`）をそのまま貼り付けてください。
4. ブラウザでログアウトするか、サーバ側のセッション有効期限が切れると HTTP 401 / 403 が返ります。その際は新しい `JSESSIONID` を再登録してください。

> [!NOTE]
> セッション Cookie を他の人に共有したり、Git リポジトリやチャットに貼り付けたりしないでください。

### 2. 直接ログイン（`/direct/session` が有効な Sakai 環境）

SSO を経由せず Sakai ローカルアカウントでログインできる環境では、`sakai_username` / `sakai_password`（または `site_N_sakai_username` / `site_N_sakai_password`）を設定できます。

- Cookie 未設定時は自動的に `POST {base_url}/direct/session` でログインし、メモリ上の `CookieJar` のみでセッションを利用します。
- Cookie とユーザー名・パスワードの**両方**を設定すると、通常は Cookie を使い、401 / 403（期限切れ）発生時のみ 1 回再ログインしてリトライします。

## ビルド・署名・パッケージ化

### 前提

- Rust（`rustup target add wasm32-wasip2`）
- `yadori` CLI（`--yadori-cli` でパス指定可）
- 署名鍵（初回のみ `yadori keygen dev.key`、**git 管理外**）

### パッケージ作成

`scripts/pack.sh` は `manifest.json` の `permissions.network` だけを一時ディレクトリ内で差し替えて署名・検査します（実ドメインをリポジトリに書き込みません）。

```bash
chmod +x scripts/pack.sh

# 単一または複数の Sakai ホストを指定
./scripts/pack.sh \
  --host panda.ecs.kyoto-u.ac.jp \
  --host hoppii.hosei.ac.jp \
  --key /path/to/sakai-dev.key \
  --out ./sakai.yadori

# ビルド済み .wasm を再利用する場合
./scripts/pack.sh \
  --host sakai.example.ac.jp \
  --key /path/to/sakai-dev.key \
  --skip-build \
  --out ./sakai.yadori
```

> [!IMPORTANT]
> 更新版を作成するときは**同じ署名鍵**を使ってください。鍵が変わると端末側の TOFU 検査で警告が出ます。

## Yadori への導入と設定

1. `sakai.yadori` を端末へ配置します（例: `adb push sakai.yadori /sdcard/Download/sakai.yadori`）。
2. Yadori の **Plugins** → **Install / Update (.yadori)** から選択し、Network / Storage 権限と発行者指紋を確認して **Install** をタップします。
3. **Configuration** でサイト 1 の `base_url`（例: `https://panda.ecs.kyoto-u.ac.jp`）と、必要なら `site_label`（例: `panda`）を入力します。2 サイト目以降は `site_2`〜`site_4` に `base_url` と `alias` を設定します。
4. **Secrets** で同じスロットの `sakai_session_cookie`（または `sakai_username` / `sakai_password`）を登録します。
5. `default_site` に普段使うサイトの呼び名を設定できます（空欄なら先頭の設定済みサイトを使います）。

## AI クライアント呼び出し例

- 登録済みサイト確認（通信なし）:
  `sakai__list_sites({})`
- セッション確認:
  `sakai__get_session_info({ "site": "panda" })`
- 履修中の講義サイト一覧:
  `sakai__list_courses({})`
- 特定サイトのお知らせ・課題確認:
  `sakai__list_announcements({ "site": "hoppii", "site_id": "2026-CS101" })`
  `sakai__list_assignments({ "site_id": "2026-CS101" })`
- 課題の下書き保存（承認プロンプトあり）:
  `sakai__save_assignment_draft({ "assignment_id": "assign-123", "submitted_text": "レポート下書き" })`
- リソースファイルのアップロード（承認プロンプトあり）:
  `sakai__upload_resource({ "site_id": "2026-CS101", "filename": "report.pdf", "content_type": "application/pdf", "content_base64": "..." })`

## テスト

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target wasm32-wasip2
printf '\0asm\015\0\001\0' | cmp -n 8 - target/wasm32-wasip2/release/sakai.wasm
```

## セキュリティ

- `sakai_session_cookie`・`sakai_username`・`sakai_password`・アクティブな Cookie 値（`JSESSIONID` 等）はプラグイン KV に保存せず、エラーメッセージ・ログ・`list_sites` 応答からも常にマスク・除外します。
- `base_url` は `https://` スキームのみを許可し、空白・`@`・`?`・`#` を含む URL を拒否します。
- `permissions.network` に登録された HTTPS ホスト以外への通信は Yadori の Egress Guard で遮断されます。
- `notifications` は未使用のため `false` とし、`yadori_plugin_sdk::notify` は使用しません。
