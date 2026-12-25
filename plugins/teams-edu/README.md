# yadori-plugin-teams-edu

[Yadori](https://github.com/kurosiko/yadori) 向けの **Microsoft Teams for Education**（Microsoft Graph Education API v1.0）対応 WASM Component（`wasm32-wasip2`）プラグインです。

## 特徴（`v0.1.0`）

- **最大 4 つの Microsoft Education アカウントを 1 プラグインで統合**（`primary`、`site_2`、`site_3`、`site_4`）
  - 空設定 `{}` でも `primary` が既定値（`tenant_id: "common"`、`https://graph.microsoft.com`、`https://login.microsoftonline.com`）で動作
  - アカウントごとに独立した `alias`、`tenant_id`、`base_url`、`auth_base_url`、および書き込み専用 `secrets` スロットを保持
- **26 ツール**（読み取り 16 / 書き込み 10）
  - `list_sites` を除くすべてのツールが任意の `site` 引数（エイリアスまたは `primary` / `site_1` / `site_2` / `site_3` / `site_4`）を受け付けます。省略時は `default_site`（未指定なら先頭のアカウント）を使います。
- **OAuth2 リフレッシュトークンによる自動更新**（`yadori-plugin-sdk::auth`）
  - Graph API が HTTP `401`（処理実行前の認証拒否）を返した場合、同スロットの `refresh_token` と `client_id`（および任意の `client_secret`）を使って `POST {auth_base_url}/{tenant_id}/oauth2/v2.0/token` を 1 回だけ呼び出し、再試行します
  - `access_token` が未設定でも、`refresh_token` と `client_id` が設定されていれば起動直後から自動取得して実行できます
  - 書き込み系ツールも HTTP `401`（`PreDispatchTokenRejected`）でのみ再試行し、非 `401` エラーでは二重送信を防止します

## 26 ツール一覧

### 読み取り（16 ツール / `default_policy: allow`）

| ツール名 | 日本語タイトル | 主な Graph API v1.0 エンドポイント | 備考 |
|---|---|---|---|
| `list_sites` | 登録済みアカウントの一覧 | （ローカル完結・HTTP 通信なし） | 秘密情報・URL パス非公開 |
| `get_me` | ログイン中ユーザーの教育情報 | `GET /v1.0/education/me` | `$select` 対応 |
| `list_classes` | 参加中のクラス一覧 | `GET /v1.0/education/me/classes` | `$filter` / `$select` / `$orderby` / `$top` |
| `get_class` | クラス詳細の確認 | `GET /v1.0/education/classes/{class_id}` | `$select` 対応 |
| `list_class_members` | クラスのメンバー一覧 | `GET /v1.0/education/classes/{class_id}/members` | `$filter` / `$select` / `$top` |
| `list_class_teachers` | クラスの教師一覧 | `GET /v1.0/education/classes/{class_id}/teachers` | `$filter` / `$select` / `$top` |
| `list_my_assignments` | 自分の課題一覧 | `GET /v1.0/education/me/assignments` | `$filter` / `$select` / `$orderby` / `$top` |
| `list_class_assignments` | クラスの課題一覧 | `GET /v1.0/education/classes/{class_id}/assignments` | `$filter` / `$select` / `$orderby` / `$top` / `$expand` |
| `get_assignment` | 課題詳細の確認 | `GET /v1.0/education/classes/{class_id}/assignments/{assignment_id}` | `$select` / `$expand` |
| `list_assignment_resources` | 課題の添付リソース一覧 | `GET /v1.0/education/classes/{class_id}/assignments/{assignment_id}/resources` | |
| `get_assignment_rubric` | 課題のルーブリック取得 | `GET /v1.0/education/classes/{class_id}/assignments/{assignment_id}/rubric` | |
| `list_submissions` | 提出物の一覧 | `GET /v1.0/education/classes/{class_id}/assignments/{assignment_id}/submissions` | `$filter` / `$select` / `$expand` / `$top` |
| `get_submission` | 提出物の詳細 | `GET /v1.0/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}` | `$select` / `$expand` |
| `list_submission_outcomes` | 提出物の評価・フィードバック一覧 | `GET /v1.0/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/outcomes` | |
| `list_modules` | クラスのモジュール一覧 | `GET /v1.0/education/classes/{class_id}/modules` | `$filter` / `$select` / `$top` |
| `list_module_resources` | モジュールのリソース一覧 | `GET /v1.0/education/classes/{class_id}/modules/{module_id}/resources` | |

### 書き込み（10 ツール / `default_policy: ask`）

| ツール名 | 日本語タイトル | 破壊的操作 | 主な Graph API v1.0 エンドポイント |
|---|---|---|---|
| `setup_submission_folder` | 提出用リソースフォルダーを準備 | いいえ | `POST .../submissions/{submission_id}/setUpResourcesFolder` |
| `add_submission_resource` | 提出物にリソースを追加 | いいえ | `POST .../submissions/{submission_id}/resources` |
| `delete_submission_resource` | 提出物のリソースを削除 | はい | `DELETE .../submissions/{submission_id}/resources/{resource_id}` |
| `submit_assignment` | 課題を提出 | はい | `POST .../submissions/{submission_id}/submit` |
| `unsubmit_assignment` | 課題の提出を取り消し | はい | `POST .../submissions/{submission_id}/unsubmit` |
| `create_assignment` | 課題を下書き作成 | いいえ | `POST /v1.0/education/classes/{class_id}/assignments` |
| `publish_assignment` | 課題を公開 | はい | `POST .../assignments/{assignment_id}/publish` |
| `update_submission_outcome` | 提出物の評価・フィードバックを更新 | いいえ | `PATCH .../submissions/{submission_id}/outcomes/{outcome_id}` |
| `return_submission` | 提出物を返却 | はい | `POST .../submissions/{submission_id}/return` |
| `reassign_submission` | 提出物を再割り当て | はい | `POST .../submissions/{submission_id}/reassign`（`Prefer: include-unknown-enum-members` 付与） |

## Microsoft Entra ID OAuth2 認証・スコープ・Refresh Token 取得手順

### 1. アプリ登録

1. [Microsoft Entra 管理センター](https://entra.microsoft.com/) で **アプリの登録** → **新規登録** を開きます。
2. 学校のアカウント種別に合わせてサポート対象アカウント種別を選択し、リダイレクト URI（例: パブリッククライアントなら `http://localhost` または `https://login.microsoftonline.com/common/oauth2/nativeclient`）を登録します。
3. **API のアクセス許可** → **アクセス許可の追加** → **Microsoft Graph** → **委任されたアクセス許可** で必要な権限を追加します。

### 2. 推奨スコープ

| 用途 | スコープ |
|---|---|
| リフレッシュトークン発行 | `offline_access` |
| クラス・メンバー参照 | `EduRoster.ReadBasic`（または `EduRoster.Read`） |
| 課題・提出物参照 | `EduAssignments.ReadBasic`（または `EduAssignments.Read`） |
| 課題の作成・公開・提出・返却・採点 | `EduAssignments.ReadWrite` |
| モジュール・リソース参照 | `EduCurricula.Read` |

> [!NOTE]
> テナントによっては管理者の同意（Admin consent）が必要な場合があります。リフレッシュ時のリクエストでは `scope=https://graph.microsoft.com/.default` を送信します。

### 3. Refresh Token の取得例（認可コードフロー）

1. ブラウザで次の認可 URL を開き、サインインしてリダイレクト先の `code` を取得します（PKCE の `code_challenge` 使用推奨）。
   ```text
   https://login.microsoftonline.com/{tenant_id}/oauth2/v2.0/authorize?client_id={client_id}&response_type=code&redirect_uri={redirect_uri}&response_mode=query&scope=offline_access%20EduRoster.ReadBasic%20EduAssignments.ReadWrite%20EduCurricula.Read
   ```
2. 取得した `code` をトークンエンドポイントへ交換し、応答の `access_token` / `refresh_token` を Yadori の Secrets へ保存します（秘密鍵やトークンは Git に含めないでください）。
   ```bash
   curl -X POST "https://login.microsoftonline.com/{tenant_id}/oauth2/v2.0/token" \
     -H "Content-Type: application/x-www-form-urlencoded" \
     -d "client_id=${CLIENT_ID}" \
     -d "grant_type=authorization_code" \
     -d "code=${AUTH_CODE}" \
     -d "redirect_uri=${REDIRECT_URI}" \
     -d "scope=offline_access https://graph.microsoft.com/.default"
   ```
   機密クライアントの場合は `-d "client_secret=${CLIENT_SECRET}"` も渡してください。

## ビルド・署名・パッケージ化

### 前提

- Rust（`rustup target add wasm32-wasip2`）
- `yadori` CLI
- Ed25519 署名鍵（初回のみ `yadori keygen teams-edu.key`、**git 管理外**）

### パッケージ作成

`manifest.json` には公式の `graph.microsoft.com` と `login.microsoftonline.com`（HTTPS / 443）が既定で含まれています。`--host` は任意で、必要な場合のみ追加ホストを重複なく追記します。

```bash
# 既定の Microsoft 公式ホストのみで署名・パッケージ化
./scripts/pack.sh \
  --key /path/to/teams-edu.key \
  --out ./teams_edu.yadori

# SharePoint 等の追加ホストを許可する場合
./scripts/pack.sh \
  --host '*.sharepoint.com' \
  --key /path/to/teams-edu.key \
  --out ./teams_edu.yadori
```

`scripts/pack.sh` はパック後に `yadori plugin inspect` を実行し、`signed=True` かつ `warnings == []` を検証します。

> [!IMPORTANT]
> 更新版を作成するときは**同じ署名鍵**を使用してください。

## Yadori への導入と設定

1. `teams_edu.yadori` を端末へ配置します（例: `adb push teams_edu.yadori /sdcard/Download/teams_edu.yadori`）。
2. Yadori の **Plugins** → **Install / Update (.yadori)** から選択し、Network / Storage 権限と発行者指紋を確認して **Install** をタップします。
3. **Configuration** は空オブジェクト `{}` のままでも `primary` が公式エンドポイント（`tenant_id: "common"`）で動作します。組織固定テナントや複数アカウント（最大 4）を使う場合は `tenant_id`、`site_label`、`default_site`、`site_2`〜`site_4` を設定します。
4. **Secrets** にアカウントごとの値を登録します（すべて任意項目）。
   - アカウント 1（`primary`）: `teams_access_token`, `teams_refresh_token`, `teams_client_id`, `teams_client_secret`
   - アカウント 2〜4（`site_2`〜`site_4`）: `site_{n}_teams_{access_token,refresh_token,client_id,client_secret}`
   - 自動更新のみ使う場合は `teams_refresh_token` と `teams_client_id`（必要なら `teams_client_secret`）だけで動作します。

## AI クライアントからの呼び出し例

- アカウント一覧確認（通信なし）: `teams_edu__list_sites({})`
- クラス一覧取得: `teams_edu__list_classes({ "top": 20 })`
- 別アカウントの自分の課題取得: `teams_edu__list_my_assignments({ "site": "grad" })`
- 提出物にリンクを追加:
  ```json
  {
    "class_id": "class-id",
    "assignment_id": "assignment-id",
    "submission_id": "submission-id",
    "resource": {
      "@odata.type": "#microsoft.graph.educationLinkResource",
      "displayName": "提出資料",
      "link": "https://example.edu/report"
    }
  }
  ```
- 採点（ポイント更新）:
  ```json
  {
    "class_id": "class-id",
    "assignment_id": "assignment-id",
    "submission_id": "submission-id",
    "outcome_id": "outcome-id",
    "points": 92.5
  }
  ```

## テスト

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target wasm32-wasip2
printf '\0asm\015\0\001\0' | cmp -n 8 - target/wasm32-wasip2/release/teams_edu.wasm
```

## セキュリティ

- `access_token`・`refresh_token`・`client_secret` はプラグイン KV（非暗号化領域）へ保存せず、ホストの暗号化 Secrets から必要スロット分のみ都度読み込みます。
- すべてのエラーメッセージ（通信エラー、Graph API エラー、OAuth エラー）から、スロット内の全秘密情報（`access_token`・`refresh_token`・`client_secret` および実行中のトークン）をマスク（`[REDACTED]`）し、生のレスポンスボディは出力しません。
- `list_sites` は HTTP 通信を行わず、秘密情報や URL パスを含めません。
- `base_url` / `auth_base_url` は `https://` のみ許可し、空白・`@`・`?`・`#` を拒否します。`tenant_id` は `/`・`\`・空白・`?`・`#`・`..` を拒否します。
- `permissions.network` に登録された HTTPS ホスト以外への通信は Yadori の Egress Guard で遮断されます。
- `notifications` は未使用のため無効（`false`）とし、`yadori_plugin_sdk::notify` は使用しません。
