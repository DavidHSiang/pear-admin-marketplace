# Pear Admin Marketplace

Pear Admin 的独立免费插件市场。目标是让开发者提交一个版本，通过审核后，访客、管理后台和 `pear-admin-laravel init` 都能下载与项目数据库匹配的插件包。

**当前进度**　已初始化 Laravel for Rust 应用。运行后可见框架欢迎页，市场页面、目录接口、投稿和审核尚未实现。

[查看实施计划、兼容基准与各阶段验收标准](docs/IMPLEMENTATION.md)

## 本地启动

建议使用 Rust 1.99 或更新版本、Node.js 24 和 PostgreSQL 18。以下步骤在仓库根目录执行。

首次从 Git 获取代码时，先安装依赖并准备本机配置。已有 `.env` 和应用密钥的工作区只需安装依赖。

```bash
npm ci
cp .env.example .env
cargo run --locked -- key:generate
```

在 `.env` 中把 `DATABASE_URL` 指向本地专用数据库，示例库名为 `pear_admin_marketplace`。确认 PostgreSQL 已启动、库已创建且账号有迁移权限。

```bash
cargo run --locked -- migrate
npm run dev
```

打开 [本机应用](http://127.0.0.1:8000)。开发命令同时启动 Web 服务、队列与 Vite。

## 检查

测试使用框架的数据库副本机制。请用专门的本地测试账号，在 `.env.testing` 或运行环境中配置 `DATABASE_URL`。该账号需要创建测试库的权限。

```bash
cargo fmt --check
cargo test --locked
npm run types:check
npm run check
npm run build
```

## 与脚手架的分工

[pear-admin-laravel](https://github.com/DavidHSiang/pear-admin-laravel) 负责开发和打包插件、生成项目及运行插件。本仓库负责目录、版本分发、开发者中心和审核台，两边通过 v2.2.0 已支持的 `catalog.json` 和 ZIP 文件对接。现有静态市场仍可使用。
