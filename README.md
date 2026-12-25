# yadori-plugins

[Yadori](https://github.com/kurosiko/yadori) 向けの **複数サイト対応 LMS WASM Component（`wasm32-wasip2`）プラグイン集**です（[ADR-0010](https://github.com/kurosiko/yadori/blob/develop/docs/adr/0010-external-plugin-repositories.md)）。

各プラグインは `plugins/<name>/` 配下に独立した Cargo プロジェクト（`Cargo.toml` / `Cargo.lock` / `manifest.json` / `scripts/pack.sh`）として配置しており、ルートに Cargo workspace を持たず個別にビルド・テスト・パッケージ化できます。

> Moodle 向けプラグインは引き続き独立リポジトリ [kurosiko/yadori-plugin-modile](https://github.com/kurosiko/yadori-plugin-modile) で管理しています。

## 収録プラグイン一覧（計 7 種 / 182 ツール）

| ディレクトリ | プラグイン ID | サービス | ツール数（読 / 書） | 主な認証方式 |
|---|---|---|---:|---|
| [plugins/manaba](plugins/manaba/README.md) | `manaba` | manaba | **28**（18 / 10） | セッション Cookie（SSO 対応）＋直接ログイン自動再取得 |
| [plugins/classroom](plugins/classroom/README.md) | `classroom` | Google Classroom | **26**（16 / 10） | Google OAuth2 Bearer＋`refresh_token` 自動更新 |
| [plugins/canvas](plugins/canvas/README.md) | `canvas` | Canvas LMS | **28**（18 / 10） | Bearer トークン＋OAuth2 `refresh_token` 自動更新（3 段階ファイルアップロード対応） |
| [plugins/webclass](plugins/webclass/README.md) | `webclass` | WebClass | **24**（16 / 8） | セッション Cookie / `login.php`（`acs_`・フレーム追跡）＋v12+ `api.php` Bearer |
| [plugins/blackboard](plugins/blackboard/README.md) | `blackboard` | Blackboard Learn | **26**（17 / 9） | OAuth2 Bearer＋`refresh_token` / `client_credentials` 自動取得 |
| [plugins/sakai](plugins/sakai/README.md) | `sakai` | Sakai（PandA / Hoppii 等） | **24**（16 / 8） | `JSESSIONID` Cookie（SSO 対応）＋`/direct/session` ログイン |
| [plugins/teams-edu](plugins/teams-edu/README.md) | `teams_edu` | Microsoft Teams for Education | **26**（16 / 10） | Microsoft Entra ID OAuth2＋`refresh_token` 自動更新 |

## ビルド・テスト・パッケージ化

### 前提

- Rust `1.100.1`（ルート `rust-toolchain.toml` で `clippy` / `rustfmt` / `wasm32-wasip2` を指定）
- `yadori` CLI（パッケージ化・検査用）
- Ed25519 署名鍵（初回のみ `yadori keygen dev.key`、**git 管理外**）

### 個別プラグインの検査・ビルド

```bash
cd plugins/<slug>
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target wasm32-wasip2
```

### `.yadori` パッケージ作成

自己ホスト型 5 種（`manaba` / `canvas` / `webclass` / `blackboard` / `sakai`）は `--host` で対象 LMS の HTTPS ホストを指定してパッケージ化します。クラウド型 2 種（`classroom` / `teams-edu`）は公式エンドポイントを `manifest.json` に内蔵しているため `--host` なしでも作成できます（追加ホストが必要な場合のみ `--host` を指定）。

```bash
# 自己ホスト型の例
cd plugins/manaba
./scripts/pack.sh \
  --host manaba.example.edu \
  --key /path/to/dev.key \
  --out ./manaba.yadori

# クラウド型の例
cd plugins/classroom
./scripts/pack.sh \
  --key /path/to/dev.key \
  --out ./classroom.yadori
```

各プラグインの詳細な認証・設定・AI クライアントからの呼び出し例は、`plugins/<slug>/README.md` を参照してください。

## 共通の設計・セキュリティ方針

- **最大 4 サイト / アカウント統合**: `primary`・`site_2`・`site_3`・`site_4` の 4 スロットを持ち、スロットごとに独立した接続先・呼び名・書き込み専用 `secrets` を保持します。
- **`list_sites` はローカル完結**: HTTP 通信を行わず、秘密情報・認証識別子・URL パスを含めないサニタイズ済み一覧のみを返します。各ツールは任意の `site` 引数で接続先を切り替えられます。
- **最小権限と書き込み保護**:
  - 読み取りツールは `default_policy: "allow"`、書き込み・提出・送信ツールは `default_policy: "ask"` を既定とします。
  - `permissions.notifications` はすべて `false`（`notify` 未 import）です。
  - 外部通信は `permissions.network` に登録した HTTPS ホストのみ Yadori の Egress Guard を経由して許可されます。
- **秘密情報保護と二重送信防止**:
  - トークン・Cookie・パスワードはプラグイン KV（非暗号化 BLOB）に保存せず、エラー文・ログにも出力しません（`yadori_plugin_sdk::auth::redact_secrets` でマスク）。
  - 書き込みツールの自動再認証リトライは処理実行前の認証拒否（`PreDispatchTokenRejected`）に限定します。

## ライセンス

[Apache License 2.0](LICENSE)
