# 市场备份、隔离还原与静态回退

适用于维护窗口中的单写实例。先关掉所有写入口、定时任务和队列，等在途事务完成。成功的 GET 会写计数，备份时也要排空下载请求。`--writes-paused` 表示维护者已完成这些步骤，工具不会代管进程。准备原数据库、还原环境和静态站点时，始终只允许一个实例写禁用记录。

## 恢复目标与信任边界

- 目录、投稿、帐号、统计和审计恢复到最近一次完整备份。备份后的下架和紧急撤回从独立记录补回，目标是零遗漏。补不齐就保持停服。
- 将数据库连接串、原有 `APP_KEY` 和其他服务密钥交给受保护的配置系统。不要在命令参数、取证日志、备份清单或网页中填写凭据。数据库备份和私有卷自身含敏感信息，另用访问控制和加密存储保护。
- 在相互独立的受限目录保存数据库备份、私有卷、禁用记录副本和当前禁用水位。将最新序号、`journalSha256` 和各备份的 `manifestSha256` 另存到有版本保留的可信记录系统。不接受同一备份自报的校验值。摘要用于核对完整性，无法证明整套介质和信任记录同时被替换前的状态。
- 使用与服务端主版本匹配的 PostgreSQL 工具，准备 `psql`、`pg_dump`、`pg_restore`、`createdb`。在市场仓库中用受支持的 Node.js 24 和锁定依赖执行命令。构建静态副本需要本地前端依赖。先对照维护窗口和备份规模实测时间，再确定生产恢复时限与备份频率。

以下路径为示例。将环境变量注入进程，给每次输出使用新名称，预建受保护的父目录。私有卷和独立禁用目录须为绝对路径，不得位于公开目录中，也不得互相包含。

```sh
export MARKET_BINARY=/srv/pear/bin/pear-admin-marketplace
export MARKET_STORAGE=/srv/pear-private
export MARKET_DISABLE_DIR=/mnt/pear-disable-live
"$MARKET_BINARY" marketplace:recovery --check
```

全新空库第一次激活正式归档时创建零号水位。仅在旧版库首次直接升级、确实从未禁用过包、当前目录逐字节匹配原版、只有一个快照且代次为零、三张禁用表和审计表均为空时，才可预建空的独立目录并执行一次 `marketplace:initialize-disables --actor="$OPERATOR" --confirm-no-prior-disables`。该命令升代并留痕。还原副本或丢失凭据时一律禁止使用此命令。

## 保存与更新

```sh
node tools/backup.mjs save --writes-paused \
  --output=/mnt/pear-backups/full-001 \
  --journal=/mnt/pear-journals/initial-001
```

保存输出的两个摘要和序号。工具核验每份上线快照的目录、注册身份、原包、插件清单、当前指针、私有修订附件及禁用链，调用 `pg_dump` 生成自定义格式归档，再保存私有卷及逐文件摘要清单。记录源中不得混入符号链接、套接字或其他特殊文件。源库继续服务后，每次下架或撤回都要单独保存新的禁用记录，更新独立保存的最新序号与 `journalSha256`。

```sh
node tools/backup.mjs journal --writes-paused \
  --output=/mnt/pear-journals/current-002
```

独立目录里的 `head.json` 指向最新序号及摘要，逐条记录绑定前一条摘要。命令只读核对这条链，可在数据库不可用时使用。确保目录与私有卷仍挂载在预期位置。水位丢失、出现缺口或多出未确认的事件时，保持停服，核查受保护的异地记录和最近一次成功写入。禁止手工降序、清空开关、删除禁用记录或用旧备份覆盖独立卷。

### 断电后只接续一条未完成的禁用记录

如果原库中的禁用记录与独立水位都停在 N，但独立卷已经完整写入唯一的 N+1 事件文件，正常核验、下载和普通恢复仍会拒绝。先离线封存原库和禁用卷，核对原运营人员、原因、待禁用的路径、同摘要别名和独立留存的记录。由维护者核对 N+1 文件的**完整文件 SHA-256**，把确认值交给 `NEXT_EVENT_SHA256`。这个值与事件 JSON 内部的业务摘要含义不同。

只对仍与 N 一致的原业务库执行以下命令。确保所有读写进程均已停止，连接明确指向该库的主实例。

```sh
"$MARKET_BINARY" marketplace:repair-head --writes-paused \
  --event-sha256="$NEXT_EVENT_SHA256" --actor="$OPERATOR" --reason="已核实断电前最后一次撤回"
"$MARKET_BINARY" marketplace:recovery --check
```

修复只允许前进一步。程序检查原链、数据库及禁用索引、可信水位、唯一多出的完整事件、前序摘要、代次、原运营权限、目标修订、停发路径和别名。通过后补回原始撤回或下架审计，持久化新水位并重新筛选目录，另记修复审计。检查结果后再次保存独立禁用清单。缺失、越序、摘要不符、范围或权限变化时继续停服，不得手改文件。如果水位已经前进，但事务尚未提交，应以完整的最新独立记录执行下面的隔离还原，不得重用单步修复。

## 还原到隔离环境

先让 `DATABASE_URL` 指向**隔离目标实例的维护库**，使用可创建库的专用身份。应用及客户端工具须连接同一实例，连接 URL 仅支持 TLS 和 `application_name` 选项。设置干净的私有卷目标路径，保留单独挂载的最新可信禁用记录。按保管记录设置 `BACKUP_DIGEST`、`LATEST_JOURNAL_DIGEST` 和 `OPERATOR`。

```sh
export MARKET_STORAGE=/srv/pear-restored-001
node tools/backup.mjs restore --writes-paused \
  --input=/mnt/pear-backups/full-001 --digest="$BACKUP_DIGEST" \
  --journal=/mnt/pear-journals/current-002 --journal-digest="$LATEST_JOURNAL_DIGEST" \
  --database=pear_market_restore_drill001 \
  --actor="$OPERATOR" --reason="隔离恢复演练"
```

备份工具为市场子进程将读写地址统一到该次操作指定的单个数据库。直接调用市场命令或启动服务时，也应核对配置文件和进程中的 `DB_CONNECTION`、`DATABASE_URL`、`DB_WRITE_URL` 及 `DB_READ_HOSTS`，避免连接旧库或其他实例。

工具先比对备份、逐文件清单、当前禁用水位和单独保存的最新记录，再用 `template0` 创建全新空库，按单事务运行 `pg_restore`。库名必须以 `pear_market_restore_` 开头，后面为 1 至 42 个小写字母、数字或下划线。已有库或已有卷一律拒绝。还原只接受可信来源的数据库归档。失败后保留隔离现场，使用新的库名和卷重试，禁止原地覆盖。

工具只回放已核对的数据库前缀之后的事件，恢复审计、禁用路径及摘要。目录会按驱动剔除失效项和必需依赖不再可用的插件。如果需要，将新目录写成新快照。系统在事务中推进代次并写入恢复理由。原库和独立水位保持原样。

将隔离服务的 `DATABASE_URL` 改为新库，再运行 `"$MARKET_BINARY" marketplace:recovery --check`。核对返回的代次、快照、目录摘要及禁用序号。验证匿名目录、一个有效包、被禁旧链接与同摘要别名、私有稿件和运营审计。检查待执行任务和邮件配置，确认隔离环境不会触发真实通知。

## 静态回退与回切

在核验成功的隔离服务环境中导出当前允许的目录、公开页面和 ZIP。只输出当前可用的依赖组合。私有稿件、旧版下载、审计、凭据及禁用记录均留在 HTTP 根目录之外。

```sh
node tools/backup.mjs export --writes-paused --output=/srv/pear-static-001
node tools/backup.mjs serve --input=/srv/pear-static-001 \
  --digest="$STATIC_MANIFEST_DIGEST" --port=8100 \
  --parent=https://admin.example.org
```

将导出返回的 `manifestSha256` 保管为 `STATIC_MANIFEST_DIGEST`。静态回退可不连接 PostgreSQL，仍须只读挂载当前可信禁用卷。服务只监听回环端口。反向代理将同源的 `/marketplace/index.html`、`/marketplace/catalog.json`、`/marketplace/packages/` 和 `/marketplace/assets/` 保持原路径转发，保留查询串和响应头，使用原先获准的 HTTPS 地址并关闭缓存。按需重复 `--parent` 指定获准宿主。不要把导出目录直接挂为普通静态文件根目录。每次请求都会核对最新禁用记录，水位变更或不能证明记录完整时整份副本返回 503。重新核验并生成新副本后才能再启用。

回切前重做禁用对账与逐包核验，访问网站、受信后台和原版向导核对同一数据库包的摘要。恢复动态入口后观察错误和审计，再按顺序恢复计数、队列、定时任务及投稿。静态期间没有动态统计或投稿处理。切换生产流量需另行授权。

## 演练记录

`cargo test --locked --test recovery` 验证断序、过旧、缺少禁用记录或包文件时会拒绝导出，验证重复回放和依赖剔除。`node --test tests/compat/recovery.test.mjs` 使用一次性 PostgreSQL 实例内的新库、本地浏览器和原版客户端。记录的还原时间从启动还原工具到新库和私有卷通过二次核验，排除构建静态页、人工切流及后续客户端验证。

本机演练使用正式归档的 31 个下载、1 份未公开投稿和备份后的 2 次禁用。恢复核验耗时 1.94 秒。恢复后旧链接和同摘要别名返回 410，静态副本排除了失效依赖，三端取得相同的 SQLite 数据字典包。再次禁用后旧静态副本停止服务。该数据仅反映这组本机样例。
