# Pear Admin Marketplace

基于 Laravel for Rust 0.5、PostgreSQL、Inertia 和 React 的独立免费插件市场。网站、Pear Admin 后台和 `pear-admin-laravel init` 共用一个发布目录。审核通过的新插件无需等待脚手架发版。

## 本地启动

准备 Rust 1.99+、Node.js 24+、PostgreSQL 18、`curl` 和 `unzip`。以下命令在仓库根目录执行，适用于首次安装。已有配置请保留原来的 `.env` 和应用密钥。

```bash
npm ci
cp .env.example .env
cargo run --locked -- key:generate
mkdir -p storage/app/marketplace storage/market-ledger
chmod 700 storage/app/marketplace storage/market-ledger
```

创建专用 PostgreSQL 数据库。在 `.env` 填写 `DATABASE_URL`，将 `MARKET_DISABLE_DIR` 设为 `storage/market-ledger` 的**绝对路径**。禁用记录和私有包不能放在公开目录中，也不能互相包含。正式环境需要独立保管禁用记录。示例配置使用本地日志邮箱。

```bash
cargo run --locked -- migrate
export PEAR_MARKET_ARCHIVE="$(sh tools/fetch-baseline.sh)"
cargo run --locked -- marketplace:import "$PEAR_MARKET_ARCHIVE" --dry-run
cargo run --locked -- marketplace:import "$PEAR_MARKET_ARCHIVE" --activate
npm run dev
```

打开[本机插件市场](http://127.0.0.1:8000/)。开发命令会同时启动 Web 服务、队列与前端。已有 v2.2.0 的 `pear-plugin-marketplace-2.2.0.zip` 时，可将 `PEAR_MARKET_ARCHIVE` 直接指向原件。初始目录包含 10 个插件的 30 份数据库安装包和 1 个后台入口包。

## 使用

- 访客可以搜索和筛选插件，按 PostgreSQL、MySQL 或 SQLite 下载，查看依赖与安装指引。市场服务自身使用 PostgreSQL。
- 从[开发者中心](http://127.0.0.1:8000/developer)注册，在本机队列日志中打开验证邮件链接。创建插件和版本，逐个上传对应数据库的 ZIP。校验通过后提交审核。市场只解析归档，不编译或执行插件。
- 使用独立已验证账号进行[审核](http://127.0.0.1:8000/reviews)与[运营](http://127.0.0.1:8000/operations)。角色由维护者通过命令行设置。审核人不能审核自己的投稿。作者和运营可以查看各自权限范围内的[下载统计](http://127.0.0.1:8000/statistics)。

从市场服务 v1.0.1 起，CLI 登录时可向 `POST /login` 传入 `"remember": true`。同一台电脑上的同一系统用户可在不同项目中复用该市场的登录状态，最长 400 天。退出该账号或更改密码会撤销长期登录。旧版客户端和网页登录默认只使用普通会话。

已安装原版 v2.2.0 的开发者可以直接连接本机市场。

```bash
pear-admin-laravel init --marketplace-url http://127.0.0.1:8000/marketplace/index.html
```

发布目录位于 `/marketplace/catalog.json`，ZIP 使用同源相对路径。后台嵌入须单独配置允许的宿主来源。切换候选地址不会改写已生成的项目。

## 文档

- [运行、角色、对账和快照回退](docs/OPERATIONS.md)
- [后台接入与三库实测](docs/EMBEDDING.md)
- [备份、隔离恢复和静态回退](docs/RECOVERY.md)
- [实施范围与验收标准](docs/IMPLEMENTATION.md)
- [脚手架仓库](https://github.com/DavidHSiang/pear-admin-laravel)
