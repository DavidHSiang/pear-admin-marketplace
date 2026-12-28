# 市场运维

## 首次激活和日常运行

先按[本地启动](../README.md)生成应用密钥并迁移数据库。用户上传、隔离区和发布包使用 `MARKET_STORAGE`，文件系统须支持硬链接。`MARKET_DISABLE_DIR` 是独立、私有、可持久写入的绝对路径。所有服务进程必须看到同一份数据。新库首次激活初始化禁用记录。不要清空、回填旧水位或把这个目录随数据库一起回滚。

仅当从尚无禁用记录的早期单快照开发库升级时，迁移后可在维护窗口指定独立空目录，确认该库从未发生下架或撤回，再执行 `marketplace:initialize-disables --actor ops --confirm-no-prior-disables`。已有禁用记录的库必须使用[恢复流程](RECOVERY.md)。

非开发启动先执行 `npm ci`、`npm run build`、`cargo build --locked --release`。以下命令均在应用根目录执行。Web 服务和 worker 分别常驻，每分钟运行一次调度命令，补派漏发任务。

```bash
target/release/pear-admin-marketplace serve --host 127.0.0.1 --port 8000
target/release/pear-admin-marketplace queue:work database --sleep=1
target/release/pear-admin-marketplace schedule:run
```

更新前端时，将同一次构建的 `public/build/manifest.json` 和静态文件一起切换并重启 Web 进程。运行中的进程会保留旧清单。滚动更新时保留上一版静态文件，等旧进程退出后再清理。验证首页和登录页引用的脚本与样式均可下载。

采用真实邮件传输前先正确设置 `APP_URL`、邮件发件人和 SMTP 连接，确认收件人能访问签名链接。保护本地日志邮箱。公开环境应关闭调试，开启 HTTPS、会话加密与安全 Cookie。仅反代上传修订的 POST 请求时允许 65 MiB 的 multipart 请求，单次一个文件，最大 64 MiB。其他请求保持原有限制。目录、包及受限页面禁止代理缓存。保留 `Content-Security-Policy` 和 `X-Frame-Options` 原始语义，避免代理给可嵌入入口追加同源限制。

## 同域官网

默认 `MARKET_SITE_MODE=false`，独立部署继续从 `/` 打开市场。网站与市场由同一台机器分流时，可将市场服务限制在回环地址，设置 `MARKET_SITE_MODE=true` 和对外的 `APP_URL`，使 Web 服务与队列使用同一来源。官网模式只信任来自 `127.0.0.1` 的转发头。网关应校验 Host、覆盖转发头，并将 `/store` 和 `/store/plugins/{id}` 转给市场。保持插件 ID 大小写，不缓存页面。

先确认这两个路径和开发者中心的返回入口，再切换官网导航。两仓的导航 JSON 应逐字一致，市场副本为 `resources/js/marketplace/navigation.json`。原版 CLI 与后台始终使用 `/marketplace/index.html`，只有这个页面允许按授权来源嵌入。

回退时先把官网入口改回 `/marketplace/index.html`。若仍经同一回环代理提供 HTTPS，保留对外 `APP_URL`，设置 `MARKET_TRUST_LOOPBACK_PROXY=true` 和 `MARKET_SITE_MODE=false`，重启市场并验证登录跳转仍为 HTTPS、`/store` 返回 404。仅启用代理信任时，开发者中心返回 `/marketplace/index.html`，官网路由保持关闭。两个开关未设置或均为 `false` 时，独立部署不信任任何额外代理。两个开关中任一开启时，唯一信任地址均为 `127.0.0.1`。

## 账号与职责

请通过数据库只读查询 `SELECT id,name,email_verified_at,role FROM users ORDER BY id` 确认人员编号。以下编号为示例。新账户默认是开发者，角色更改记录操作者和原因，恢复开发者身份使用 `developer`。

```bash
cargo run --locked -- marketplace:role 2 reviewer --actor maintainer --reason '负责插件审核'
cargo run --locked -- marketplace:role 3 operator --actor maintainer --reason '负责下架和撤回'
cargo run --locked -- marketplace:role 4 official --actor maintainer --reason '管理官方私有插件及付费商品'
```

每个账号只有一个角色。请使用单独的已验证账号管理官方插件，保留独立审核人。角色变更会替换原有角色。

- 私有插件只允许已验证且具有 `official` 角色的作者本人创建、管理和下载。其他官方账号也无法读取。撤销角色后，旧资料、版本和 ZIP 仍会保留，工作台和个人库不再展示，旧下载链接返回 404。恢复原账号的官方角色后可以重新访问。
- 私有功能插件可依赖同一作者已保存的当前私有版本。请先保存主插件，再保存扩展。校验和保存时都会核对各数据库驱动的依赖链及循环。其他作者的私有插件、未保存的修订和主题不能作为依赖。公开或付费插件仍只使用公开目录及宿主内置依赖。
- 付费和私有发布资格分别判断。撤销 `official` 后，该账号的付费商品停止对外展示，待审版本不可发布，已发布的付费包仍可由原作者查看和下载。重新授予资格后，之前处于上架状态的商品会恢复展示。下架商品可由原官方作者在工作台重新上架。

新版本先执行 `cargo run --locked -- migrate`，再使用同步构建的服务、队列和页面。现有插件默认为公开免费。付费发布资格集中在 `paid_publishers` 数据库视图，工作台、API、审核和市场展示共同使用这项判断。当前仅已验证的官方账号符合条件，未开放交易。个人库下载必须经过 `/developer/library/` 的登录检查。请勿把文件存储目录暴露为静态资源，备份需包含完整的 `MARKET_STORAGE`。

审核时核对资料变更、安装包摘要、适配说明和预览。目录变化后必须重新预览。功能插件正常换版保留历史链接。[主题](THEMES.md)换版或下架后旧链接立即失效。常规下架封禁指定路径，紧急撤回同时封禁同摘要别名，依赖该包的失效变体一并退出目录。撤回后清理任何旧代理缓存，已选中问题包的向导需重新打开并改选可用版本。已下载的文件无法远程收回。

公开下载统计按 UTC 日期、插件、版本和数据库汇总成功响应的 GET 请求。重复下载、对账和自动化检查也会计数。HEAD、失败和已禁用请求不计数。统计不代表安装成功或客户端完整接收。恢复后审计中的恢复前修订编号仅标识原库记录。

## 发布独立图库

原版 v2.2.0 归档中的 `photo 2.0.0` 是「图片上传」。保留这份归档和历史下载链接，新图库通过开发者工作台送审。迁移后仅已验证的 `official` 账号能登记小写 `photo`，类型选「功能插件」，发布方式选「公开免费」。该账号撤销官方身份后不能再维护或发布图库，已审核的公开下载仍有效。

1. 在独立图库项目运行 `sh checks/build.sh`，按 `dist/SHA256SUMS` 核对安装包。在市场新建 `photo`，资料与 `plugin.toml` 保持一致，选择业务插件、默认启用，无依赖。创建版本 `3.0.0`。
2. 在工作台分两次上传 `dist/sqlite/photo-3.0.0.zip` 和 `dist/postgres/photo-3.0.0.zip`。第二次勾选保留已上传的包。两份 ZIP 建表脚本不同，不能将同一份源码包同时标为两个数据库。该版没有 MySQL 包。
3. 校验通过后提交审核。独立审核人核对数据库、摘要、版本与更新说明。市场检查 ZIP 结构、清单和依赖声明，数据库脚本和菜单行为需要在对应宿主中验证。
4. 发布后确认 `/marketplace/catalog.json` 中只有一项 `photo`，从各自的 `downloads` 路径下载并核对摘要。旧版下载路径保持有效。下架不会自动重新上架 2.0.0，旧版 CLI 仍可能提供其本地内置副本。

在下方测试环境中额外设置 `PEAR_GALLERY_DIST` 指向独立项目的 `dist` 绝对路径，运行 `cargo test --locked --test review gallery:: -- --test-threads=1` 可用实际两份 3.0.0 包验证送审、下载和下架。

## 本机 HTTPS 候选源

在未发布新投稿的候选环境，用固定 v2.2.0 正式归档做一次基线比对。工具只接受回环 HTTPS 源，CA 仅供本次连接使用。候选地址不含路径，反代必须保留 `/marketplace/`。任一响应头、摘要、路径、证书、状态或长度异常即停止切换并保持原站。

```bash
export PEAR_MARKET_ARCHIVE="$(sh tools/fetch-baseline.sh)"
export PEAR_CANDIDATE_ORIGIN=https://127.0.0.1:32120
export PEAR_CANDIDATE_CA=/absolute/path/to/test-ca.pem
node tools/verify-market.mjs
```

`candidate.test.mjs` 在一次性目录生成临时证书，自动启动候选环境并验证改写错误。原版 v2.2.0 CLI 使用自带的公共根证书，测试中通过回环转发器访问由本次 CA 校验的 HTTPS 源。浏览器限本次公钥直连。实际接入旧版 CLI 时请使用公开受信证书，或用仅本机可见的 HTTP 回环地址。当前交付没有分配或启用公网域名。

## 回退快照

从运营记录选择目标快照，先预检，再把结果中的代次与目标摘要传给激活命令。以下以快照 12 为例。

```bash
cargo run --locked -- marketplace:rollback 12 --dry-run
cargo run --locked -- marketplace:rollback 12 --activate \
  --generation 17 --catalog-sha256 "$TARGET_SHA256" \
  --actor maintainer --reason '切回已复核的目录'
```

`TARGET_SHA256` 须为本次预检返回的 `catalog_sha256`，`17` 替换为实际 `generation`。被禁用、文件不全或代次过期时不得强行切换。恢复前先校验独立禁用记录和文件，再按[备份恢复手册](RECOVERY.md)演练。

## 复验

准备专用测试库。当前终端的 `DATABASE_URL` 指向该库，账号有创建临时测试库的权限。安装 PostgreSQL 同主版本客户端、OpenSSL、zip、unzip 和对应 Chromium。`PEAR_ADMIN_CLI` 指向未修改的 v2.2.0 正式完整版，或在独立目录用 `cargo install --locked --root "$PWD/target/pear-cli" --version '=2.2.0' pear-admin-laravel` 安装。Cargo 安装版首次使用需要能下载对应模板。

```bash
export PEAR_MARKET_ARCHIVE="$(sh tools/fetch-baseline.sh)"
npm ci
npm exec -- playwright-core install chromium
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
npm run types:check
npm run check
npm run build
node --test --test-concurrency=1 tests/compat/{cli,public-market,store,developer,restricted,themes,published,verify,candidate,switch,static,recovery}.test.mjs
```

真实后台另按[嵌入验收](EMBEDDING.md)准备。三个原版后台均把 `PEAR_MARKETPLACE_URL` 设为 `https://127.0.0.1:32120/marketplace/index.html` 后，可分别复验动态站和带禁用记录保护的静态应急副本。

```bash
PEAR_EMBED_HTTPS=1 node --test tests/compat/embed.test.mjs
PEAR_EMBED_HTTPS=1 PEAR_EMBED_STATIC=1 node --test tests/compat/embed.test.mjs
```
