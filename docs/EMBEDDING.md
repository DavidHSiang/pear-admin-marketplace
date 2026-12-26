# 在 Pear Admin 中打开市场

独立浏览使用 `/` 或 `/marketplace/index.html`。不要把后台会话发给市场。用户先在原后台登录并通过菜单权限检查，由入口插件追加 `?db=sqlite&embed=1` 等参数。页面使用项目实际数据库，不提供切库或账号操作。下载来自同一站点下的 `/marketplace/packages/`。

## 配置

1. 在市场端设置 `MARKET_FRAME_ANCESTORS=https://admin.example.org,https://admin2.example.org` 并重启。使用准确的来源，包含协议和非默认端口，不带路径、尾斜杠或通配符。多层嵌套要列出所有祖先。空值或任何不合法项会拒绝整组。仅本地和测试环境允许带显式端口的回环 HTTP。
2. 在 v2.2.0 生成的后台安装并启用独立入口 ZIP，给相应角色分配插件市场权限。为后台服务进程设置 `PEAR_MARKETPLACE_URL=https://market.example.org/marketplace/index.html`。不要附加参数或片段。重启后台。此变量在 CLI 使用时指向市场目录，二者应按服务分别设置。
3. 最外层反代保留应用的 `Content-Security-Policy`、`Referrer-Policy`、`Cache-Control` 和 `X-Content-Type-Options`。仅对允许嵌入的成功 HTML 不加 `X-Frame-Options`，不重复注入 CSP。根路径和其他 HTML 保留 `frame-ancestors 'none'` 与 `DENY`，切勿在整个站点关闭防护。保留请求原始查询串，关闭目录与 ZIP 的缓存。

## 本机跨站复验

仅使用隔离的测试项目、临时数据库和随机密钥。准备 Node.js 24+、PostgreSQL 的 createdb/dropdb、Rust、原版 CLI 2.2.0 与正式发行 ZIP。`PEAR_ADMIN_CLI`、`PEAR_MARKET_ARCHIVE` 指向对应绝对路径，`DATABASE_URL` 指向有建库权限的测试库。测试会在此实例临时建库，完成后删除自己创建的库。

```sh
npm ci
npm exec -- playwright-core install chromium
npm run build
node --test --test-concurrency=1 tests/compat/cli.test.mjs tests/compat/public-market.test.mjs
```

跨站测试还需三个实际运行的原版后台。分别以 `pear-admin-laravel init <目录> --minimal --db-driver <驱动>` 生成，在每个目录运行 `pear-admin-laravel plugin install --path <正式归档解出的入口包绝对路径> --enable`。为每个后台配置独立数据库、APP_KEY、回环监听端口和 APP_URL。`PEAR_MARKETPLACE_URL=http://127.0.0.1:32120/marketplace/index.html` 指向由测试进程启动的回环代理。启动前先构建前端、执行迁移，确认测试库账号 1 具备权限，账号 2 没有市场权限。

在临时后台设置 `APP_ENV=testing`、`SESSION_DRIVER=database`、`SESSION_ENCRYPT=true`、`SESSION_COOKIE=pear_visual_fixture` 和 `PEAR_FIXTURE`（指向私有目录中尚不存在的文件，例如 `/tmp/isolated/pg`）。将本仓库 `tests/compat/market_host.rs` 复制为该后台的 `tests/market_host.rs`，执行 `cargo test --locked --test market_host`。测试通过框架测试接口创建两个临时会话。以同一配置运行该后台。该步骤覆盖后台会话、路由与菜单鉴权，未模拟验证码登录。不要在正式后台执行或提交会话。

`PEAR_EMBED_CONFIG` 指向以下结构的本地 JSON 文件。Chromium 使用 localhost 打开后台，127.0.0.1 打开市场，从而建立不同站点。

```json
{
  "port": 32120,
  "postgres": {"origin":"http://localhost:32121","admin":"/tmp/isolated/pg","limited":"/tmp/isolated/pg.limited"},
  "sqlite": {"origin":"http://localhost:32122","admin":"/tmp/isolated/sl","limited":"/tmp/isolated/sl.limited"},
  "mysql": {"origin":"http://localhost:32123","admin":"/tmp/isolated/my","limited":"/tmp/isolated/my.limited"}
}
```

执行 `node --test tests/compat/embed.test.mjs`。可将 `PEAR_EVIDENCE` 设为私有截图目录。测试比较独立站、受权菜单和原版命令行获取的字典包，额外检查阻止第三方 Cookie、错误参数、未授权端口、多层祖先和模拟代理冲突。会话过期请生成新文件并更新配置。结束后停止三个临时后台并销毁其会话和测试数据。
