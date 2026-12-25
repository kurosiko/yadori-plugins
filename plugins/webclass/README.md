# yadori-plugin-webclass

[Yadori](https://github.com/kurosiko/yadori) 向けの **複数 WebClass サイト対応** WASM Component（`wasm32-wasip2`）プラグインです。

## 特徴（`v0.1.0`）

- **最大 4 つの WebClass サイトを 1 プラグインで統合**（`primary`、`site_2`、`site_3`、`site_4`）
  - サイトごとに独立した `base_url`、`alias`、`webclass_path`（未指定時は `webclass`）、および書き込み専用 `secrets` スロットを保持
  - 既存の単一サイト設定（`base_url` のみ）とも互換
- **外部クレート最小構成**（`yadori-plugin-sdk` / `serde` / `serde_json` のみ）
  - 純 Rust の HTML パーサー・CookieJar・Percent エンコーダー・Base64 デコーダー・`multipart/form-data` ビルダーを内蔵
- **WebClass 固有仕様への対応**
  - リダイレクト `Location` や HTML リンク・フォーム内の `acs_` アクセストークンを自動抽出・保持
  - 同一ホストの `<frame>` / `<iframe>`（`txtbk_frame.php`、`qstn_frame.php` など）を追跡して教材本文や設問フォームを取得
  - 同一ホスト HTTPS リダイレクトのみ最大 5 ホップまで追跡し、別ホストへ Cookie を絶対に転送しない
- **3 種類の認証方式と自動再ログイン**
  - セッション Cookie（SSO / Shibboleth / CAS 環境向け）
  - `login.php` フォームログイン（`username` / `password`）
  - WebClass REST API Bearer トークン（`/{webclass_path}/api.php/rest/...`）
  - Cookie 期限切れ時は事前検証（`PreDispatchTokenRejected`）で 1 回のみ自動再ログインし、最終書き込み POST の非認証エラーでは二重送信しない

## 24 ツール一覧

すべての WebClass ツールは任意の `site` 引数（エイリアスまたは `primary` / `site_1` / `site_2` / `site_3` / `site_4`）を受け付けます。省略時は `default_site`（未指定なら先頭の設定済みサイト）を使います。

### 読み取り（16 ツール・`default_policy: allow`）

| ツール名 | タイトル | 主な用途 |
|---|---|---|
| `list_sites` | 登録済みサイトの一覧 | 設定済みサイトの slot・alias・host・auth_mode を確認（通信なし） |
| `get_user_info` | ユーザー情報の確認 | ログイン中のユーザー情報・REST API `/users/me` 取得 |
| `list_courses` | 履修中のコース一覧 | 履修コース一覧（HTML または REST API） |
| `list_announcements` | お知らせ一覧 | 全体またはコース内のお知らせ一覧 |
| `get_course_contents` | コース内容の確認 | コース内の教材・レポート・小テスト・アンケート一覧 |
| `list_course_materials` | 教材一覧 | コース内の資料・教科書コンテンツ一覧 |
| `get_material_content` | 教材の内容取得 | フレーム追跡込みで教材本文と添付リンクを取得 |
| `list_reports` | レポート課題一覧 | コース内のレポート課題一覧 |
| `get_report_detail` | レポート課題の詳細 | 課題説明・提出状況・締切・提出フォーム項目を取得 |
| `list_quizzes` | 小テスト一覧 | コース内の小テスト一覧 |
| `get_quiz_detail` | 小テストの詳細 | 受験条件・設問・選択肢・フォーム項目を取得 |
| `list_surveys` | アンケート一覧 | コース内のアンケート一覧 |
| `get_survey_detail` | アンケートの詳細 | 設問・選択肢・フォーム項目を取得 |
| `get_grades` | 成績の確認 | 成績一覧（`api_token` 設定時は REST API を優先） |
| `list_messages` | メッセージ一覧 | 受信箱 / 送信済みのメッセージ一覧 |
| `get_message_detail` | メッセージの詳細 | メッセージ本文・添付・返信フォーム項目を取得 |

### 書き込み・提出（8 ツール・`default_policy: ask`）

| ツール名 | タイトル | 破壊的操作 | 主な用途 |
|---|---|---|---|
| `save_report_draft` | レポートの下書きを保存 | いいえ | レポート本文を一時保存 |
| `submit_report` | レポートを提出 | はい | テキストおよび任意の Base64 ファイルを提出 |
| `upload_report_file` | レポートにファイルを添付 | いいえ | `multipart/form-data` でファイルを添付 |
| `start_quiz` | 小テストを開始 | いいえ | 小テスト受験を開始し初期画面の設問を返す |
| `save_quiz_answers` | 小テストの解答を保存 | いいえ | 進行中の小テスト解答を保存 |
| `finish_quiz` | 小テストを終了して提出 | はい | 解答を送信し採点・提出を確定 |
| `submit_survey` | アンケートの回答を送信 | はい | アンケート回答を送信 |
| `send_message` | メッセージを送信 | はい | 新規メッセージまたは返信を送信 |

## 認証手順（Cookie / ログイン / API トークン）

スロット 1 のシークレットキー名です（スロット 2〜4 は先頭に `site_2_` / `site_3_` / `site_4_` を付与）。すべて任意（`required: false`）です。

| キー名 | 内容 |
|---|---|
| `webclass_session_cookie` | ブラウザから取得したセッション Cookie（例: `PHPSESSID=...; WC_SESSION=...`） |
| `webclass_username` | WebClass ログイン ID |
| `webclass_password` | WebClass パスワード |
| `webclass_api_token` | WebClass REST API の Bearer トークン |

### 1. Cookie 認証（SSO / Shibboleth / CAS 環境向け）
ブラウザで WebClass にログイン後、開発者ツールのリクエストヘッダーから対象ホストの `Cookie` 値をコピーし、`webclass_session_cookie` に登録します。`username` / `password` は SSO のみの環境では空欄のまま利用できます。

### 2. 直接ログイン認証（`login.php`）
大学が WebClass 標準ログイン画面を提供している場合、`webclass_username` と `webclass_password` を設定すると、必要に応じて `login.php` の hidden 項目と `acs_` トークンを取得してログインします。Cookie と併用すると、Cookie 期限切れ時に 1 回だけ自動再ログインします。

### 3. REST API トークン認証（`api.php/rest/...`）
WebClass REST API が有効な環境では、`webclass_api_token` を設定すると `get_user_info` / `list_courses` / `get_course_contents` / `get_grades`（`contents/{id}/scores` 等）で `Authorization: Bearer <token>` を使用します。HTML 取得を強制したい場合は `use_api: false` を指定します。

## ビルド・署名・パッケージ化

### 前提

- Rust（`rustup target add wasm32-wasip2`）
- `yadori` CLI
- 署名鍵（初回のみ `yadori keygen dev.key`、**git 管理外**）

### パッケージ作成

`scripts/pack.sh` は `manifest.json` の `permissions.network` だけを差し替えて一時領域で署名・検査します（実ドメインをリポジトリに書き込まない）。

```bash
./scripts/pack.sh \
  --host els.your-university.ac.jp \
  --key /path/to/webclass-dev.key \
  --out ./webclass.yadori
```

複数サイトを使う場合は `--host` を繰り返し指定します。

```bash
./scripts/pack.sh \
  --host els-a.example.ac.jp \
  --host els-b.example.ac.jp \
  --key /path/to/webclass-dev.key \
  --out ./webclass.yadori
```

> [!IMPORTANT]
> 更新版を作るときは**同じ署名鍵**を使ってください。鍵が変わると端末側の TOFU 検査で警告が出ます。

## Yadori への導入と設定

1. `webclass.yadori` を端末へ配置します（例: `adb push webclass.yadori /sdcard/Download/webclass.yadori`）。
2. Yadori の **Plugins** → **Install / Update (.yadori)** から選択し、Network / Storage 権限と発行者指紋を確認して **Install** をタップします。
3. **Configuration** で `base_url`（必須、`https://` のみ）、必要に応じて `site_label`・`webclass_path`（既定 `webclass`）・`default_site` および `site_2`〜`site_4` を設定します。
4. **Secrets** で各サイトスロットの Cookie・ユーザー名・パスワード・API トークンを登録します。

## AI クライアントからの呼び出し例

- まず `webclass__list_sites` で設定済みサイトの `slot`・`alias`・`host`・`auth_mode` を確認できます。
- サイトを切り替えてコースを取得: `webclass__list_courses({ "site": "grad" })`
- 成績を REST API 経由で確認: `webclass__get_grades({ "contents_id": "12345", "use_api": true })`
- レポートを提出（`default_policy: ask` によりユーザー承認が必要）:
  `webclass__submit_report({ "course_id": "1001", "contents_id": "9001", "text": "本文", "filename": "report.pdf", "filecontent_base64": "..." })`

## テスト

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target wasm32-wasip2
printf '\0asm\015\0\001\0' | cmp -n 8 - target/wasm32-wasip2/release/webclass.wasm
```

## セキュリティ

- Cookie・パスワード・API トークンはプラグイン KV（非暗号化 BLOB）へ保存せず、エラー文・ログ・`list_sites` 応答にも含めません。
- `permissions.network` に登録された HTTPS ホスト以外への通信は Yadori の Egress Guard で遮断されます。
- 同一ホスト HTTPS リダイレクトのみ追跡し、他ホストへ Cookie や Authorization ヘッダーを転送しません。
- `url` 引数を受け付けるツールは同一ホスト HTTPS を検証し、他ホスト URL へのアクセスを拒否します。
- `notifications` は未使用のため無効（`false`）とし、`yadori_plugin_sdk::notify` は使用しません。
