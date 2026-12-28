# Pear Admin Marketplace

基于 Laravel for Rust 0.5、PostgreSQL、Inertia 和 React 的独立插件市场。网站、Pear Admin 后台和 `pear-admin-laravel init` 共用公开免费目录。网站还提供官方账号的个人插件库和付费商品展示。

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
- 从[开发者中心](http://127.0.0.1:8000/developer)注册，在本机队列日志中打开验证邮件链接。创建插件和版本，逐个上传对应数据库的 ZIP。市场只解析归档，不编译或执行插件。
- 使用独立已验证账号进行[审核](http://127.0.0.1:8000/reviews)与[运营](http://127.0.0.1:8000/operations)。角色由维护者通过命令行设置。审核人不能审核自己的投稿。作者和运营可以查看各自权限范围内的[下载统计](http://127.0.0.1:8000/statistics)。

### 主题插件

[浏览本机主题市场](http://127.0.0.1:8000/marketplace/themes)或从「开发者中心 → 新建插件」选择「主题」。接入官网时入口为 `/store/themes`。可按前台、后台、全站筛选。每款主题只需一个通用 ZIP，由后台「主题管理」预览和启用。

```bash
pear-admin-laravel plugin init seaside --kind theme --target both
cd seaside
pear-admin-laravel plugin dev --watch
```

参阅[主题开发、发布和安装](docs/THEMES.md)，了解打包、人工审核、作者个人库、独立主题目录和升级方式。以下发布权限同样适用于主题。

### 发布方式

| 类型 | 谁可以创建 | 校验通过后 | 下载范围 |
| --- | --- | --- | --- |
| 公开免费 | 已验证账号 | 提交人工审核，通过后进入公开目录 | 所有人 |
| 私有 | 已验证的官方发布账号 | 点击「存入个人库」，无需人工审核 | 仅保有官方身份的作者本人 |
| 官方付费 | 已验证的官方发布账号 | 提交独立审核，通过后展示资料和价格，作者可上下架 | 仅作者本人，暂未开放购买 |

普通开发者可以公开发布免费插件。若只需留存源码，运行 `pear-admin-laravel plugin build` 即可在本机生成 ZIP，无需登录或上传。

官方发布账号可在[个人插件库](http://127.0.0.1:8000/developer/library)按数据库类型下载当前版本。新版本在保存或审核通过前不替换现有版本。发布方式和价格在创建时确定。价格以人民币元输入，支持 0.01 至 999999.99 元。已公开插件沿用原有访问方式。

使用开发版脚手架和本机市场的[官方发布账号](docs/OPERATIONS.md#账号与职责)，在新插件的目录中执行以下命令。请将 `article` 换成实际插件 ID。

```bash
export PEAR_MARKETPLACE_URL=http://127.0.0.1:8000
pear-admin-laravel login
pear-admin-laravel plugin publish --access private
pear-admin-laravel plugin download article --driver sqlite --output-dir ../downloads
```

官方发布账号可以在另一个新插件目录使用 `pear-admin-laravel plugin publish --access paid --price 19.90`。市场尚未接入支付，商品详情仅展示价格。私有和付费插件不会写入公开下载目录、静态导出、嵌入市场或项目初始化向导。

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
