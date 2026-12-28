# 发布与安装前台、后台及全站主题

## 开发者发布

先确认脚手架支持 `plugin init --kind theme`，市场已完成[升级](#从旧版市场升级)。普通开发者可发布免费主题。只有已验证的官方账号可以创建私有或付费主题。

创建主题时通过 `--target` 选择适用范围。旧命令省略此参数时仍创建后台主题。

| 适用范围 | 参数 | `theme.json` 配置 |
| --- | --- | --- |
| 后台 | `admin` | 根对象配置管理界面和登录页 |
| 前台 | `frontend` | 只填写 `frontend` 对象，供访客页面与适配的功能插件使用 |
| 全站 | `both` | 同时填写根对象的后台配置和 `frontend` 对象 |

以下示例连接本机运行的独立市场。使用其他市场时将地址换成对应的 HTTPS 地址。

```bash
export PEAR_MARKETPLACE_URL=http://127.0.0.1:8000/marketplace/
pear-admin-laravel plugin init seaside --kind theme
cd seaside
pear-admin-laravel plugin dev --watch
```

预览结束后按 Ctrl+C，在同一目录继续。把 `plugin.toml` 的名称、单行简介、作者和版本号改为实际内容，用主题截图替换预览图。

```bash
pear-admin-laravel plugin build
pear-admin-laravel login
pear-admin-laravel plugin publish --changelog "首个公开版本"
```

网页也能完成发布。在「开发者中心 → 新建插件」选择「主题」，按清单填写 ID、名称和介绍。新建版本，上传 `dist/` 下的 ZIP。校验通过后核对预览图，再提交审核。一个版本只需要一个通用包，省略 `--driver`。插件类型、访问方式及价格创建后不可改。功能插件和主题共用 ID 空间，内置主题 `pear` 保留。

| 发布方式 | 首次发布参数 | 可见范围 |
| --- | --- | --- |
| 免费 | 默认或 `--access free` | 独立审核通过并上架后进入主题市场与公开下载目录 |
| 私有 | `--access private` | 校验后存入个人库，只有仍具备官方身份的作者本人可查看、下载 |
| 官方付费 | `--access paid --price 19.90` | 独立审核通过并上架后展示预览和售价，暂未开放购买，只有作者本人可下载 |

审核员在审核详情查看送审截图、修订记录和文件摘要。审核员不能审核自己的投稿。替换版本时，上一版本在新版本通过审核前继续可用。换版或下架后原公开链接失效。运营停发的文件不能通过重新上架恢复，作者需提交新版本。

## Theme API 1

```toml
[plugin]
id = "seaside"
kind = "theme"
name = "海岸"
version = "1.0.0"
description = "明亮的后台主题"
author = "梨园"

[theme]
api = 1
target = "admin"
entry = "theme.json"
preview = "preview.png"
```

`theme.json` 只允许声明式外观配置。以下示例使用浅色导航和分栏登录页。

```json
{
  "light": { "primary": "#11665A", "onPrimary": "#FFFFFF" },
  "layout": { "navigation": "side-light", "radius": 8 },
  "login": { "layout": "split" }
}
```

创建全站主题时，执行 `pear-admin-laravel plugin init lagoon --kind theme --target both`。清单中的 `[theme]` 仍使用 `api = 1`，把 `target` 设为 `"both"`。下例为后台使用浅色导航，为前台设置分栏首页和网格列表。

```json
{
  "layout": { "navigation": "side-light", "radius": 8 },
  "frontend": {
    "layout": { "homepage": "split", "listing": "grid", "width": 1200 }
  }
}
```

若只开发前台主题，使用 `target = "frontend"`，并在上例中仅保留 `frontend` 对象。登录配置 `login` 仅可用于后台。市场从通过校验的 ZIP 读取范围，按修订保存。审核时可以核对本次与上次的适用范围。

- ZIP 与解压后总量均不得超过 8 MiB。清单可直接放在根目录，或放在唯一的一级目录下。版本使用语义化版本号。市场发布要求名称、版本、ID 和简介与修订一致。作者可留空。
- 包内仅包含清单、主题配置、预览图及可选的 `login.image`。预览图命名为 `preview.png`、`preview.jpg`、`preview.jpeg` 或 `preview.webp`。登录插图放在 `assets/` 的下一层。图片每边不超过 3072 像素，总像素不超过 4194304。
- 市场对图片解码并重新编码，网页仅展示处理后的 PNG。公开下载仍为审核通过的原始 ZIP。含脚本、Rust 源码、HTML、CSS、SVG、符号链接、路径穿越或额外文件的主题会被拒绝。
- 背景与正文、主色与对应文字的对比度至少为 4.5。完整字段取值见 [Theme API 1 校验器](../src/theme_package.rs)。

## 安装与切换

支持主题的项目可在「系统管理 → 主题管理」里浏览主题市场，也可从[独立主题市场](http://127.0.0.1:8000/marketplace/themes)下载 ZIP 后手动上传。按主题的适用范围检查前台访客页面、登录页和工作台的预览，再确认启用。下载和安装不会自动切换正在使用的主题。

私有主题可由符合资格的作者从「个人插件库」下载。以下示例在目标项目根目录执行，将 `mytheme` 和版本替换为实际信息。

```bash
pear-admin-laravel plugin download mytheme --output-dir ../downloads
pear-admin-laravel plugin install --path ../downloads/mytheme-1.0.0.zip
pear-admin-laravel theme list
pear-admin-laravel theme use mytheme
pear-admin-laravel theme rollback
```

已安装全站主题后，可用 `pear-admin-laravel theme use lagoon --target both` 同时切换，也可用 `--target frontend` 或 `--target admin` 只切换一端。

## 从旧版市场升级

先备份数据库、私有卷和独立禁用记录，再按[运营指南](OPERATIONS.md)迁移数据库并同步更新 Web 服务、队列和前端资源。升级至支持多种主题范围的市场时，新增迁移将已校验的旧主题修订标记为 `admin`。不修改原始 ZIP、版本或摘要。切换期间请暂停提交，确保队列和 Web 使用相同版本。旧版 `/marketplace/catalog.json` 与三种数据库变体继续保持原协议。静态回退包只覆盖原功能插件。主题目录、审核、个人库与上下架需要动态服务。

反向代理需将以下路径交给市场应用，禁止缓存受限资源、动态目录、预览和下载响应。

| 路径 | 用途 |
| --- | --- |
| `/marketplace/themes` | 独立浏览入口 |
| `/store/themes` | 官网浏览入口，仅在 `MARKET_SITE_MODE=true` 时可用 |
| `/marketplace/themes.json` | 旧版目录，只提供免费且已上架的后台主题，格式为 `{"format":1,"themes":[...]}` |
| `/marketplace/themes-v2.json` | 免费且已上架的三种主题，格式为 `{"format":2,"themes":[...]}`，每项增加 `target` |
| `/marketplace/themes/{id}-{sha256}.png` | 已上架免费或付费主题的预览图 |
| `/marketplace/themes/{id}-{sha256}.zip` | 已上架免费主题的原始包 |
| `/developer/theme-previews/{revision}` | 当前作者或符合条件的独立审核员查看修订截图 |
| `/developer/library/{revision}/universal` | 作者个人库的受限下载 |

目录每项包含 `id`、`name`、`author`、`description`、`version`、`api`、`preview`、`file`、`size`、`sha256`。`file` 与 `preview` 相对于同源 `/marketplace/`。免费目录最多容纳 256 款主题且不超过 1 MiB，超限会拒绝本次发布或上架。主题上架与换版独立于原功能插件快照。只有通过校验的公开 ZIP 下载请求计入统计。

开发者工作台及个人库保留 `theme_api: 1` 并返回 `theme_targets: ["admin","frontend","both"]`。旧市场不提供范围列表时，只发布后台主题。主题资料与修订使用 `kind: "theme"`，分类为 `extension`，依赖列表为空，默认启用为否。上传沿用版本修订接口，内部包类型为 `universal`。普通插件修订不写入新字段。

### 本地验证

按[测试准备](OPERATIONS.md#复验)设置独立数据库和原版插件归档后执行以下命令。

```bash
cargo test --locked --test review themes::
npm run build
node --test tests/compat/themes.test.mjs
```

使用支持主题的开发版脚手架联调时，另设 `PEAR_THEME_CLI=1` 并将 `PEAR_ADMIN_CLI` 指向该二进制。原版兼容性测试继续使用固定的 v2.2.0。
