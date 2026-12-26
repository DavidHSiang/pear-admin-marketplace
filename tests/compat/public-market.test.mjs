import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright-core';
import { archive, catalogPath, run, sha256, withMarket } from './market.mjs';

const entry = '/marketplace/index.html';
const catalog = JSON.parse(run('unzip', ['-p', archive, 'catalog.json']));
const dict = catalog.plugins.find((item) => item.id === 'dict');
let browser;

before(async () => {
    execFileSync('npm', ['run', 'build'], { stdio: 'inherit' });
    const executablePath = process.env.CHROMIUM_PATH ?? chromium.executablePath();
    browser = await chromium.launch(existsSync(executablePath) ? { executablePath } : { channel: 'chrome' });
    console.log('Chromium ' + browser.version());
});
after(async () => {
    await browser?.close();
});

function marketTest(name, visit) {
    test('market-' + name, () =>
        withMarket('sqlite', async ({ origin, requests }) => {
            const page = await browser.newPage({
                baseURL: origin,
                locale: 'zh-CN',
                viewport: { width: 1280, height: 820 },
            });
            page.setDefaultTimeout(5000);
            const errors = [];
            page.on('pageerror', (error) => errors.push(error.message));
            const link = (name) => page.getByRole('link', { name, exact: true });
            const button = (name) => page.getByRole('button', { name, exact: true });
            const search = page.getByRole('searchbox', { name: '搜索名称或 ID' });
            const db = page.getByRole('combobox', { name: '项目数据库' });
            const titles = () => page.locator('article h2').allTextContents();
            try {
                await visit({ page, origin, requests, link, button, search, db, titles });
                assert.deepEqual(errors, []);
            } finally {
                await page.close();
            }
        }),
    );
}

async function download(page, control, item, keyboard = false) {
    const pending = page.waitForEvent('download');
    if (keyboard) await control.press('Enter');
    else await control.click();
    const file = await pending;
    assert.equal(file.url(), new URL('/marketplace/' + item.file, page.url()).href);
    assert.equal(file.suggestedFilename(), item.file.split('/').at(-1));
    const bytes = readFileSync(await file.path());
    assert.equal(bytes.length, item.size);
    assert.equal(sha256(bytes), item.sha256);
    assert.deepEqual(bytes, run('unzip', ['-p', archive, item.file]));
}

marketTest('filters', async ({ page, origin, requests, search, db, titles, button, link }) => {
    await page.context().addCookies([{ name: 'irrelevant', value: 'test', url: origin }]);
    const [request, response] = await Promise.all([
        page.waitForRequest('**' + catalogPath),
        page.goto(entry, { waitUntil: 'domcontentloaded' }),
    ]);
    assert.equal(response.status(), 200);
    await page.getByText('数据字典', { exact: true }).waitFor();
    assert.equal(await request.headerValue('cookie'), null);
    assert.deepEqual(
        await titles(),
        catalog.plugins.map((item) => item.name),
    );
    assert.equal(await search.count(), 1, '公开市场应提供名称或 ID 搜索');
    await search.fill('字典');
    assert.deepEqual(await titles(), ['数据字典']);
    await search.fill(' DICT ');
    await button('业务功能').click();
    await db.selectOption('sqlite');
    assert.deepEqual(await titles(), ['数据字典']);
    const query = new URL(page.url()).searchParams;
    assert.equal(query.get('q').trim(), 'DICT');
    assert.equal(query.get('db'), 'sqlite');
    assert.equal(query.get('category'), 'business');
    await button('开发示例').click();
    await page.getByText('没有匹配的插件').waitFor();
    assert.deepEqual(await titles(), []);
    await button('清除筛选').click();
    assert.equal(await search.evaluate((el) => el === document.activeElement), true);
    assert.equal(await db.inputValue(), '');
    assert.equal((await titles()).length, 10);
    await search.fill('dict');
    await db.selectOption('sqlite');
    assert.deepEqual(
        requests.map((r) => r.path),
        [catalogPath],
    );
    await download(page, link('下载 ZIP · 数据字典 · SQLite'), dict.downloads.sqlite);
    assert.deepEqual(
        requests.map((r) => r.path),
        [catalogPath, '/marketplace/' + dict.downloads.sqlite.file],
    );
    await page.reload();
    await link('下载 ZIP · 数据字典 · SQLite').waitFor();
    assert.deepEqual(await titles(), ['数据字典']);
});

marketTest('filters-recovery', async ({ page, search, db, titles, button }) => {
    const gate = Promise.withResolvers();
    let attempt = 0;
    await page.route('**' + catalogPath, async (route) => {
        attempt++;
        if (attempt === 1) {
            await gate.promise;
            return route.abort();
        }
        if (attempt === 2) return route.fulfill({ json: { format: 1, plugins: [] } });
        const plugin = { ...dict, id: 'newWidget', name: '新工具', downloads: { sqlite: dict.downloads.sqlite } };
        return route.fulfill({ json: { format: 1, plugins: [plugin] } });
    });
    await page.goto(entry + '?q=NewWidget&db=mysql');
    await page.getByText('正在加载插件…').waitFor();
    assert.equal(await page.locator('[aria-busy=true]').count(), 1);
    gate.resolve();
    await page.getByText('插件目录加载失败').waitFor();
    await button('重试').click();
    await page.getByText('暂无上架插件').waitFor();
    await button('刷新目录').click();
    await page.getByText('没有匹配的插件').waitFor();
    assert.equal(await search.inputValue(), 'NewWidget');
    assert.equal(await db.inputValue(), 'mysql');
    await button('清除筛选').click();
    assert.deepEqual(await titles(), ['新工具']);
    await page.locator('article').getByText('SQLite').waitFor();
    assert.equal(attempt, 3);
});

marketTest('filters-invalid', async ({ page }) => {
    const plugins = Array.from({ length: 257 }, (_, i) => ({
        ...dict,
        id: 'sample' + i,
        downloads: { sqlite: { ...dict.downloads.sqlite, file: 'packages/sqlite/sample' + i + '.zip' } },
    }));
    await page.route(
        '**' + catalogPath,
        (route) => route.fulfill({ json: { format: 1, plugins: plugins.slice(0, 256) } }),
        { times: 1 },
    );
    await page.goto(entry);
    await page.locator('article').last().waitFor();
    assert.equal(await page.locator('article').count(), 256);
    const invalid = [
        { format: 1, plugins: [{ ...dict, category: ['business'] }] },
        { ...catalog, connector: { ...catalog.connector, file: 'packages/unknown.zip' } },
        { format: 2, plugins: [] },
        { format: 1, plugins: [dict, dict] },
        { format: 1, plugins },
        { format: 1, plugins: [], padding: '好'.repeat(350000) },
    ];
    for (const file of [
        'https://example.invalid/evil.zip',
        '/packages/sqlite/a.zip',
        'packages/mysql/a.zip',
        'packages/sqlite/../evil.zip',
        'packages/sqlite/%2e%2e/a.zip',
        'packages/sqlite/a.zip#x',
        'packages/sqlite/a.zip?x',
        'packages/sqlite/a$(whoami).zip',
    ]) {
        invalid.push({ format: 1, plugins: [{ ...dict, downloads: { sqlite: { ...dict.downloads.sqlite, file } } }] });
    }
    for (const change of [{ size: -1 }, { size: 1.2 }, { sha256: 'bad' }]) {
        invalid.push({
            format: 1,
            plugins: [{ ...dict, downloads: { sqlite: { ...dict.downloads.sqlite, ...change } } }],
        });
    }
    for (const response of invalid) {
        await page.route('**' + catalogPath, (route) => route.fulfill({ json: response }), { times: 1 });
        await page.goto(entry + '?db=sqlite');
        await page.getByRole('alert').getByText('插件目录加载失败').waitFor();
        assert.equal(await page.locator('a[download]').count(), 0);
    }
});

async function screenshot(page, name) {
    if (process.env.PEAR_MARKET_SCREENSHOTS) {
        await page.screenshot({ path: process.env.PEAR_MARKET_SCREENSHOTS + '/' + name + '.png' });
    }
}

const widths = [1280, 390, 320, 768, 1024];
async function viewport(page, width) {
    await page.setViewportSize({ width, height: width === 390 ? 844 : 820 });
}

async function noOverflow(page) {
    assert.ok(
        await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
        '页面宽度超出 ' + page.viewportSize().width,
    );
}

marketTest('home', async ({ page, origin, titles, search }) => {
    const foreign = [];
    page.on('request', (request) => {
        if (new URL(request.url()).origin !== origin) foreign.push(request.url());
    });
    for (const route of ['/', entry]) {
        for (const width of widths) {
            await viewport(page, width);
            const response = await page.goto(route);
            assert.equal(response.status(), 200);
            assert.equal(await response.headerValue('set-cookie'), null);
            await page.getByText('数据字典', { exact: true }).waitFor();
            assert.deepEqual(
                await titles(),
                catalog.plugins.map((item) => item.name),
            );
            assert.equal(await page.locator('html').getAttribute('lang'), 'zh-CN');
            assert.equal(await search.isVisible(), true);
            await noOverflow(page);
            const card = await page.locator('article').first().boundingBox();
            assert.ok(card.y + card.height <= page.viewportSize().height);
            assert.equal(
                await page
                    .locator('article')
                    .evaluateAll((elements) => elements.filter((el) => el.offsetTop === elements[0].offsetTop).length),
                width >= 1120 ? 3 : width >= 720 ? 2 : 1,
            );
            if (route === '/') await screenshot(page, 'home-' + width);
        }
    }
    assert.deepEqual(foreign, []);
});

marketTest('detail', async ({ page, db, link, requests }) => {
    await page.goto(entry + '?db=sqlite#plugin/realip');
    await page.getByText('真实 IP', { exact: true }).first().waitFor();
    assert.equal(await page.locator('h1').textContent(), '真实 IP');
    await link('日志管理').click();
    await page.getByRole('heading', { name: '日志管理', level: 1 }).waitFor();
    await page.goBack();
    await page.getByRole('heading', { name: '真实 IP', level: 1 }).waitFor();
    await link('返回市场').click();
    await link('数据字典').click();
    await page.getByText(dict.downloads.sqlite.sha256, { exact: true }).waitFor();
    await db.selectOption('mysql');
    const item = dict.downloads.mysql;
    await page.getByText(item.sha256, { exact: true }).waitFor();
    assert.equal(new URL(page.url()).searchParams.get('db'), 'mysql');
    assert.equal(await page.getByText(dict.downloads.sqlite.sha256).count(), 0);
    assert.ok((await page.locator('main').innerText()).includes(item.file.split('/').at(-1)));
    await download(page, link('下载 ZIP · 数据字典 · MySQL'), item);
    assert.deepEqual(
        requests.map((r) => r.path),
        [catalogPath, '/marketplace/' + item.file],
    );
});

marketTest('detail-partial', async ({ page, db, link }) => {
    const plugins = [
        { ...dict, downloads: { sqlite: dict.downloads.sqlite }, optional: ['absent', 'otherDriver'] },
        {
            ...dict,
            id: 'otherDriver',
            name: '异库插件',
            downloads: { mysql: dict.downloads.mysql },
            optional: ['otherDriver'],
        },
        { ...catalog.plugins.find((p) => p.id === 'realip'), required: ['gone'] },
        { ...catalog.plugins.find((p) => p.id === 'log'), required: [], optional: ['log'] },
    ];
    await page.route('**' + catalogPath, (route) => route.fulfill({ json: { format: 1, plugins } }));
    await page.goto(entry + '?db=mysql#plugin/dict');
    await page.getByText('此版本没有 MySQL 安装包').waitFor();
    assert.equal(await page.locator('a[download]').count(), 0);
    await db.selectOption('sqlite');
    await link('下载 ZIP · 数据字典 · SQLite').waitFor();
    await page
        .getByText(/absent/)
        .first()
        .waitFor();
    for (const [id, message] of [
        ['log', /循环依赖/],
        ['realip', /暂缺必需依赖「gone」/],
        ['DICT', /此插件已下架或链接有误/],
        ['%FA', /此插件已下架或链接有误/],
    ]) {
        await page.goto(entry + '?db=sqlite#plugin/' + id);
        await page.getByText(message).first().waitFor();
        assert.equal(await page.locator('a[download]').count(), 0);
        await link('返回市场').click();
        await page.getByRole('heading', { level: 1, name: '插件市场' }).waitFor();
    }
    assert.equal(await page.locator('article a[download]').count(), 1);
});

marketTest('guides', async ({ page, origin, link, button, db, titles }) => {
    await page.addInitScript(() => {
        Object.defineProperty(navigator, 'clipboard', {
            value: {
                writeText: async (value) => {
                    window.copied = value;
                },
            },
        });
    });
    await page.goto(entry + '?db=sqlite#plugin/dict');
    await link('下载 ZIP · 数据字典 · SQLite').waitFor();
    assert.equal(await button('复制安装命令').count(), 1);
    await db.selectOption('mysql');
    await button('复制安装命令').click();
    await page.getByText('已复制').waitFor();
    assert.equal(
        await page.evaluate(() => window.copied),
        'pear-admin-laravel plugin install --path "$HOME/Downloads/dict-2.0.0-mysql.zip" --enable',
    );
    await link('安装指南').first().click();
    await page.getByRole('heading', { level: 1, name: '安装指南' }).waitFor();
    assert.match(await page.locator('main').innerText(), /shasum -a 256/);
    await link('接入后台').click();
    await page.getByText(catalog.connector.sha256, { exact: true }).waitFor();
    await download(page, link('下载后台接入包'), catalog.connector);
    await button('复制入口地址').click();
    assert.equal(await page.evaluate(() => window.copied), origin + entry);
    assert.ok((await page.locator('main').innerText()).includes('system:marketplace:main'));
    await link('返回市场').click();
    await link('数据字典').waitFor();
    assert.equal((await titles()).length, 10);
});

marketTest('guides-partial', async ({ page, button, link }) => {
    await page.addInitScript(() => {
        Object.defineProperty(navigator, 'clipboard', {
            value: {
                writeText: async () => {
                    throw new DOMException('Denied', 'NotAllowedError');
                },
            },
        });
    });
    await page.route('**' + catalogPath, (route) =>
        route.fulfill({ json: { format: 1, plugins: [catalog.plugins[0]] } }),
    );
    await page.goto(entry + '?db=sqlite#guide');
    await button('复制安装命令').click();
    await page.getByText('请手动复制').waitFor();
    assert.match(await page.evaluate(() => getSelection().toString()), /dept-1.0.0-sqlite\.zip/);
    await link('接入后台').click();
    await page.getByText('后台接入包暂不可用').waitFor();
    assert.equal(await page.locator('a[download]').count(), 0);
    assert.equal(await button('复制安装命令').count(), 0);
    await page.unroute('**' + catalogPath);
    await page.route('**' + catalogPath, (route) => route.fulfill({ json: { format: 1, plugins: [] } }));
    await page.goto(entry + '?db=postgres#guide');
    await page.getByText(/备份/).first().waitFor();
    assert.equal(await button('复制安装命令').count(), 0);
});

marketTest('keyboard', async ({ page, search, db, button, link }) => {
    await page.goto('/');
    await link('数据字典').waitFor();
    const focus = () =>
        page.evaluate(
            () =>
                document.activeElement.getAttribute('aria-label') ||
                document.activeElement.textContent.trim().slice(0, 22),
        );
    const key = (key) => page.keyboard.press(key);
    const trace = [];
    await key('Tab');
    assert.equal(await focus(), '跳到内容');
    await key('/');
    assert.equal(await focus(), '搜索名称或 ID');
    trace.push(await focus());
    await search.fill('数据字典');
    await key('/');
    assert.equal(await search.inputValue(), '数据字典/');
    await key('Backspace');
    await key('Tab');
    assert.equal(await focus(), '项目数据库');
    trace.push(await focus());
    await key('ArrowDown');
    await key('Enter');
    // macOS opens the native picker on the first arrow press.
    if ((await db.inputValue()) === '') await key('p');
    assert.equal(await db.inputValue(), 'postgres');
    for (let i = 0; i < 8 && (await focus()) !== '数据字典'; i++) await key('Tab');
    assert.equal(await focus(), '数据字典');
    trace.push(await focus());
    await key('Enter');
    await page.getByRole('heading', { name: '数据字典', level: 1 }).waitFor();
    await page.locator('h1:focus').waitFor();
    assert.ok((await page.title()).includes('数据字典'));
    await page.goBack();
    await page.locator('article h2 a:focus').waitFor();
    assert.equal(await focus(), '数据字典');
    assert.equal(await search.inputValue(), '数据字典');
    await page.goForward();
    await page.locator('h1:focus').waitFor();
    await key('Tab');
    assert.equal(await focus(), '项目数据库');
    await key('Tab');
    assert.equal(await focus(), '下载 ZIP · 数据字典 · PostgreSQL');
    trace.push(await focus());
    await download(page, link(await focus()), dict.downloads.postgres, true);
    await page.goBack();
    await page.locator('article h2 a:focus').waitFor();
    await key('/');
    await search.fill('找不到');
    await button('清除筛选').press('Enter');
    assert.equal(await focus(), '搜索名称或 ID');
    trace.push(await focus());
    console.log('键盘焦点 ' + trace.join(' → '));
    await key('Shift+Tab');
    await page.keyboard.press('Control+/');
    assert.notEqual(await focus(), '搜索名称或 ID');
    await page.evaluate(() =>
        document.dispatchEvent(new KeyboardEvent('keydown', { key: '/', isComposing: true, bubbles: true })),
    );
    assert.notEqual(await focus(), '搜索名称或 ID');
});

marketTest('keyboard-screens', async ({ page, link }) => {
    for (const width of widths) {
        await viewport(page, width);
        for (const [name, hash, title] of [
            ['detail', 'plugin/realip', '真实 IP'],
            ['guide', 'guide', '安装指南'],
            ['connect', 'connect', '接入后台'],
            ['old', 'plugin/removed', '此插件已下架或链接有误'],
        ]) {
            await page.goto(entry + '?db=sqlite#' + hash);
            await page.getByRole('heading', { name: title, level: 1 }).waitFor();
            assert.equal(await page.locator('h1').count(), 1);
            await noOverflow(page);
            if (width === 1280 || width === 390) await screenshot(page, name + '-' + width);
        }
    }
    const id = 'x'.repeat(64);
    const plugin = {
        ...dict,
        id,
        name: '很长的名称'.repeat(15),
        description: '用途'.repeat(128),
        downloads: { sqlite: { ...dict.downloads.sqlite, file: 'packages/sqlite/' + id.repeat(3) + '.zip' } },
    };
    await page.route('**' + catalogPath, (route) => route.fulfill({ json: { format: 1, plugins: [plugin] } }));
    for (const width of [320, 390, 1280]) {
        await viewport(page, width);
        await page.goto('/?db=sqlite');
        await link(plugin.name).waitFor();
        await noOverflow(page);
        await screenshot(page, 'single-' + width);
        await link(plugin.name).click();
        await page.locator('h1:focus').waitFor();
        await noOverflow(page);
        await screenshot(page, 'long-' + width);
    }
    await page.unroute('**' + catalogPath);
    await page.route('**' + catalogPath, (route) => route.fulfill({ json: { format: 1, plugins: [] } }));
    await page.goto('/');
    await page.getByText('暂无上架插件').waitFor();
    for (const width of [390, 1280]) {
        await viewport(page, width);
        await noOverflow(page);
        await screenshot(page, 'empty-' + width);
    }
});
marketTest('locked', async ({ page, db, search, button, link, requests }) => {
    const lock = async () => {
        await page.getByText('项目数据库 · SQLite', { exact: true }).waitFor();
        const query = new URL(page.url()).searchParams;
        assert.deepEqual(query.getAll('db'), ['sqlite']);
        assert.deepEqual(query.getAll('embed'), ['1']);
        assert.equal(await link('接入后台').count(), 0);
        assert.equal(await link('Pear Admin').count(), 0);
        assert.equal(await db.count(), 0);
        assert.ok(
            (await page.locator('a[download]').evaluateAll((nodes) => nodes.map((n) => n.pathname))).every((path) =>
                path.includes('/sqlite/'),
            ),
        );
    };
    await page.goto(entry + '?db=sqlite&embed=1');
    await link('数据字典').waitFor();
    assert.equal(await db.count(), 0, '嵌入页不能切换数据库');
    await lock();
    await search.fill('找不到');
    await page.getByText('没有匹配的插件').waitFor();
    await button('清除筛选').press('Enter');
    await lock();
    await link('真实 IP').press('Enter');
    await link('日志管理').press('Enter');
    await page.getByRole('heading', { level: 1, name: '日志管理' }).waitFor();
    await lock();
    await page.goBack();
    await lock();
    await link('安装指南').press('Enter');
    await page.getByRole('heading', { level: 1, name: '安装指南' }).waitFor();
    await lock();
    await link('返回市场').press('Enter');
    await link('数据字典').press('Enter');
    await page.getByRole('heading', { level: 1, name: '数据字典' }).waitFor();
    await page.reload();
    await page.getByRole('heading', { level: 1, name: '数据字典' }).waitFor();
    await lock();
    await download(page, link('下载 ZIP · 数据字典 · SQLite'), dict.downloads.sqlite, true);
    assert.deepEqual(
        requests.map((r) => r.path),
        [catalogPath, catalogPath, '/marketplace/' + dict.downloads.sqlite.file],
    );
    await page.goto(entry + '?db=sqlite&embed=1#connect');
    await lock();
    assert.equal(await link('下载后台接入包').count(), 0);
});

marketTest('locked-invalid', async ({ page, requests, button }) => {
    for (const path of [
        'embed=1',
        'embed=1&db=',
        'embed=1&db=bad',
        'embed=1&db=mysql&db=sqlite',
        'embed=1&db=mysql&d%62=mysql',
        'embed=1&embed=1&db=mysql',
        'embed=2&db=mysql',
    ]) {
        await page.goto(entry + '?' + path + '#plugin/dict');
        await page.getByRole('alert').getByText('无法确认项目数据库，请从后台重新打开').waitFor();
        assert.equal(await page.locator('a,button,input,select,code').count(), 0);
    }
    assert.equal(requests.length, 0);
    await page.goto(entry + '?db=bogus');
    await button('清除筛选').click();
    assert.equal(new URL(page.url()).searchParams.has('db'), false);
});

marketTest('keyboard-reflow', async ({ page, search, db, link }) => {
    // A 1280 × 820 display at 200% has a 640 × 410 CSS pixel viewport.
    const session = await page.context().newCDPSession(page);
    await session.send('Emulation.setDeviceMetricsOverride', {
        width: 640,
        height: 410,
        deviceScaleFactor: 2,
        mobile: false,
    });
    await page.goto('/');
    await search.fill('dict');
    await db.selectOption('mysql');
    await noOverflow(page);
    await link('数据字典').press('Enter');
    await page.locator('h1:focus').waitFor();
    await noOverflow(page);
    await download(page, link('下载 ZIP · 数据字典 · MySQL'), dict.downloads.mysql, true);
});

marketTest('detail-order', async ({ page, link }) => {
    const plugin = (id, required = [], optional = []) => ({
        ...dict,
        id,
        name: id,
        required,
        optional,
        downloads: { sqlite: { ...dict.downloads.sqlite, file: 'packages/sqlite/' + id + '.zip' } },
    });
    const plugins = [
        plugin('root', ['first', 'second']),
        plugin('first', [], ['second']),
        plugin('second', ['shared']),
        plugin('shared'),
        plugin('circle', ['loop']),
        plugin('loop', ['circle']),
    ];
    await page.route('**' + catalogPath, (route) => route.fulfill({ json: { format: 1, plugins } }));
    await page.goto(entry + '?db=sqlite#plugin/root');
    await link('下载 ZIP · root · SQLite').waitFor();
    assert.deepEqual(await page.locator('.enable-order li').allTextContents(), ['shared', 'second', 'first', 'root']);
    await page.goto(entry + '?db=sqlite#plugin/circle');
    await page
        .getByRole('alert')
        .filter({ hasText: /循环依赖/ })
        .waitFor();
    assert.equal(await page.locator('a[download]').count(), 0);
});
