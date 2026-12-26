import assert from 'node:assert/strict';
import { once } from 'node:events';
import { readFileSync, statSync } from 'node:fs';
import { createServer, request } from 'node:http';
import { createServer as secureServer } from 'node:https';
import { certificate } from './tls.mjs';
import { bridge, headersFor } from './candidate.mjs';
import { fallback } from '../../tools/backup.mjs';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { chromium } from 'playwright-core';
import { drivers, host, listen, run, sha256, verifyProject, withMarket } from './market.mjs';

const config = JSON.parse(readFileSync(process.env.PEAR_EMBED_CONFIG, 'utf8'));
const labels = { postgres: 'PostgreSQL', mysql: 'MySQL', sqlite: 'SQLite' };
const secure = process.env.PEAR_EMBED_HTTPS === '1';
const proxyOrigin = (secure ? 'https://' : 'http://') + host + ':' + config.port;
const endpoint = proxyOrigin + '/marketplace/index.html';
const route = '/system/marketplace/';
const frameHost = 'http://localhost:' + (config.port + 5);
const allowed = drivers.map((driver) => {
    const { origin } = config[driver];
    assert.match(origin, /^http:\/\/localhost:\d+$/, '只使用隔离测试后台的 localhost 端口');
    return origin;
});

allowed.push(frameHost);

async function exportedSite(market) {
    const output = join(market.cwd, 'fallback');
    const result = run(
        process.execPath,
        [resolve(import.meta.dirname, '../../tools/backup.mjs'), 'export', '--output=' + output, '--writes-paused'],
        {
            cwd: market.cwd,
            env: { ...market.service, MARKET_BINARY: market.binary },
            timeout: 120000,
        },
    );
    const { manifestSha256 } = JSON.parse(result);
    return createServer(await fallback(output, manifestSha256, market.service.MARKET_DISABLE_DIR, allowed));
}

function proxyTo(upstream, tls, receipts) {
    const serve = tls ? secureServer.bind(null, tls) : createServer;
    const server = serve((req, res) => {
        if (req.headers.host !== new URL(proxyOrigin).host || !req.url.startsWith('/') || req.method !== 'GET') {
            return res.writeHead(400).end();
        }
        if (req.url === '/set-probe') {
            return res
                .writeHead(200, {
                    'content-type': 'text/html',
                    'set-cookie': 'thirdparty=1; Secure; SameSite=None; HttpOnly; Path=/',
                })
                .end();
        }
        if (req.url === '/probe') {
            // No cookie values leave the proxy. Compare first-party and embedded browser behavior.
            return res
                .writeHead(200, { 'content-type': 'text/html', 'cache-control': 'no-store' })
                .end(req.headers.cookie?.includes('thirdparty=1') ? 'present' : 'absent');
        }
        const incoming = request(
            upstream,
            {
                path: req.url,
                headers: { host: req.headers.host, accept: req.headers.accept || '*/*' },
            },
            (source) => {
                const headers = [...source.rawHeaders];
                if (receipts && source.statusCode === 200 && /\.(?:json|zip)$/.test(req.url)) {
                    const chunks = [];
                    source.on('data', (b) => chunks.push(b));
                    source.on('end', () => {
                        const data = Buffer.concat(chunks);
                        receipts.push({
                            path: req.url,
                            status: source.statusCode,
                            bytes: data.length,
                            sha256: sha256(data),
                        });
                    });
                }
                if (server.conflict) headers.push('X-Frame-Options', 'SAMEORIGIN');
                res.writeHead(source.statusCode, headers);
                source.pipe(res);
            },
        );
        incoming.on('error', () => res.writeHead(502).end());
        incoming.end();
    });
    return server;
}

function policy(headers, embed) {
    const values = (name) => headers.filter((h) => h.name.toLowerCase() === name).map((h) => h.value);
    const csp = values('content-security-policy');
    assert.equal(csp.length, 1, 'CSP 应由单一配置控制');
    const matches = csp[0]
        .split(/[,;]/)
        .map((s) => s.trim())
        .filter((s) => /^frame-ancestors(?:\s|$)/i.test(s));
    assert.equal(matches.length, 1, '应仅有一处 frame-ancestors');
    const frames = matches[0];
    if (embed) {
        assert.deepEqual(values('x-frame-options'), [], '反代不能增加冲突的 X-Frame-Options');
        assert.deepEqual(
            frames
                .split(/\s+/)
                .slice(1)
                .sort((a, b) => a.localeCompare(b)),
            [...allowed].sort((a, b) => a.localeCompare(b)),
        );
    } else {
        assert.equal(frames, "frame-ancestors 'none'");
        assert.deepEqual(values('x-frame-options'), ['DENY']);
    }
    assert.deepEqual(values('x-content-type-options'), ['nosniff']);
}

async function session(ctx, origin, file) {
    const cookie = readFileSync(file, 'utf8').trim();
    assert.equal(statSync(file).mode & 0o077, 0, '请仅允许当前用户读取测试会话');
    await ctx.addCookies([{ name: 'pear_visual_fixture', value: cookie, url: origin, httpOnly: true }]);
}

async function downloadDict(page, root, driver, expected) {
    const search = root.getByRole('searchbox', { name: '搜索名称或 ID' });
    await search.fill('dict');
    const detail = root.getByRole('link', { name: '数据字典', exact: true });
    await detail.focus();
    await detail.press('Enter');
    const title = root.getByRole('heading', { level: 1, name: '数据字典', exact: true });
    await title.waitFor();
    assert.equal(await title.evaluate((el) => el.ownerDocument.location.hash), '#plugin/dict');
    const link = root.getByRole('link', { name: '下载 ZIP · 数据字典 · ' + labels[driver], exact: true });
    await link.waitFor();
    const url = new URL(await link.getAttribute('href'), endpoint);
    assert.equal(url.origin, proxyOrigin);
    assert.equal(url.pathname, expected.path);
    const [download] = await Promise.all([page.waitForEvent('download'), link.press('Enter')]);
    assert.equal(download.url(), url.href);
    const data = readFileSync(await download.path());
    assert.equal(data.length, expected.bytes);
    assert.equal(sha256(data), expected.sha256);
}

async function loginAndEmbed(browser, entry, driver, expected) {
    const { origin, admin, limited } = config[driver];
    const ctx = await browser.newContext({ viewport: { width: 1400, height: 900 } });
    try {
        const redirect = async () => ctx.request.get(origin + route, { maxRedirects: 0 });
        const anon = await redirect();
        assert.equal(anon.status(), 302);
        assert.match(anon.headers().location, /passport\/login/);
        await session(ctx, origin, limited);
        assert.equal((await redirect()).status(), 403);
        await session(ctx, origin, admin);
        const authorized = await redirect();
        assert.equal(authorized.status(), 302);
        assert.equal(authorized.headers().location, entry);
        const page = await ctx.newPage();
        page.setDefaultTimeout(10000);
        const cdp = await ctx.newCDPSession(page);
        await cdp.send('Network.enable');
        await cdp.send('Network.setCookieControls', {
            enableThirdPartyCookieRestriction: true,
            disableThirdPartyCookieMetadata: true,
            disableThirdPartyCookieHeuristics: true,
        });
        await page.goto(proxyOrigin + '/set-probe');
        await page.goto(proxyOrigin + '/probe');
        assert.equal(await page.locator('body').innerText(), 'present');
        await page.goto(origin);
        await page.reload();
        await page.evaluate((src) => {
            const probe = document.createElement('iframe');
            probe.src = src;
            probe.id = 'cookie-check';
            document.body.append(probe);
        }, proxyOrigin + '/probe');
        await page.frameLocator('#cookie-check').getByText('absent').waitFor();
        await page.locator('#cookie-check').evaluate((el) => el.remove());
        const item = page.locator('#side a[menu-url="/system/marketplace/"]');
        await item.waitFor({ state: 'attached' });
        if (!(await item.isVisible()))
            await page
                .locator('#side .layui-nav-item')
                .filter({ has: page.locator('a[menu-url="/system/marketplace/"]') })
                .locator(':scope > a')
                .click();
        await item.click();
        const selector = 'iframe[src*="/system/marketplace/"]';
        const embedded = page.frameLocator(selector);
        const lock = embedded.getByText('项目数据库 · ' + labels[driver], { exact: true });
        await lock.waitFor();
        assert.equal(await embedded.getByRole('combobox').count(), 0);
        const frame = page.frames().find((f) => f.url() === entry);
        assert.ok(frame, '导向地址未锁定目标库');
        if (process.env.PEAR_EVIDENCE)
            await page.screenshot({ path: join(process.env.PEAR_EVIDENCE, driver + '-host.png') });
        await page.locator(selector).evaluate((el) => el.style.setProperty('width', '480px', 'important'));
        await frame.goto(entry);
        await lock.waitFor();
        assert.ok(
            await frame.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1 && innerWidth <= 480),
        );
        const search = embedded.getByRole('searchbox', { name: '搜索名称或 ID' });
        await search.fill('not-a-plugin');
        await embedded.getByRole('button', { name: '清除筛选' }).first().press('Enter');
        assert.equal(await search.inputValue(), '');
        if (process.env.PEAR_EVIDENCE)
            await page.locator(selector).screenshot({ path: join(process.env.PEAR_EVIDENCE, driver + '-narrow.png') });
        await downloadDict(page, embedded, driver, expected);
    } finally {
        await ctx.close();
    }
}

async function verifyFrames(browser, entry) {
    const sandbox = createServer((_, res) =>
        res.writeHead(200, { 'content-type': 'text/html' }).end('<body>untrusted</body>'),
    );
    const local = createServer((_, res) =>
        res.writeHead(200, { 'content-type': 'text/html' }).end('<body>test frame</body>'),
    );
    const ctx = await browser.newContext();
    try {
        const port = await listen(sandbox);
        const outsider = 'http://localhost:' + port;
        const authorized = frameHost;
        local.listen(config.port + 5, host);
        await once(local, 'listening');
        // Keep an allowed intermediate origin while changing just the top ancestor.

        const page = await ctx.newPage();
        page.setDefaultTimeout(6000);
        async function insert(parent, src) {
            await parent.evaluate(
                (src) =>
                    new Promise((resolve) => {
                        const iframe = document.createElement('iframe');
                        iframe.src = src;
                        iframe.onload = () => resolve();
                        document.body.appendChild(iframe);
                    }),
                src,
            );
        }
        async function rejected(top, src, nested = false) {
            await page.goto(top);
            if (nested) await insert(page, authorized);
            const parent = nested ? page.frames().find((f) => f.url() === authorized + '/') : page.mainFrame();
            assert.ok(parent);
            const denial = page.waitForEvent('console', {
                predicate: (m) => m.type() === 'error' && /frame-ancestors/.test(m.text()),
            });
            await Promise.all([denial, insert(parent, src)]);
            assert.ok(!page.frames().some((f) => f.url() === src), '未授权页面不应加载');
        }
        await rejected(outsider, entry);
        await rejected(outsider, entry, true);
        await rejected(authorized, proxyOrigin + '/?embed=1&db=sqlite');
        await rejected(authorized, endpoint + '?embed=1&embed=1&db=sqlite');
        await rejected(authorized, endpoint);
        await page.goto(authorized);
        const invalid = endpoint + '?embed=1&db=unsupported';
        // The read-only fallback denies invalid frames at the HTTP boundary.
        const backup = process.env.PEAR_EMBED_STATIC === '1';
        if (backup) {
            await rejected(authorized, invalid);
            await page.goto(invalid);
        } else await insert(page, invalid);
        const error = backup ? page : page.frameLocator('iframe');
        await error
            .getByText(/数据库/)
            .first()
            .waitFor();
        assert.equal(await error.locator('a[download],input,button,select').count(), 0);
        assert.equal(await error.getByRole('link').count(), 0);
    } finally {
        await ctx.close();
        if (local.listening) await local[Symbol.asyncDispose]();
        if (sandbox.listening) await sandbox[Symbol.asyncDispose]();
    }
}

for (const driver of drivers) {
    test('embed-' + driver, { timeout: 300000 }, async (t) => {
        await withMarket(
            driver,
            async (market) => {
                const entry = endpoint + '?db=' + driver + '&embed=1';
                const expected = market.expected.requests[1];
                const tls = secure ? await certificate(market.cwd) : null;
                const site = process.env.PEAR_EMBED_STATIC === '1' ? await exportedSite(market) : null;
                const upstream = site ? 'http://' + host + ':' + (await listen(site)) : market.origin;
                const proxy = proxyTo(upstream, tls, site ? market.requests : null);
                const browser = await chromium.launch({
                    args: tls ? ['--ignore-certificate-errors-spki-list=' + tls.spki] : [],
                });
                try {
                    proxy.listen(config.port, host);
                    await once(proxy, 'listening');
                    const page = await browser.newPage();
                    page.setDefaultTimeout(10000);
                    const read = async (path) =>
                        tls
                            ? headersFor(path, tls.ca)
                            : (await page.request.get(path, { maxRedirects: 0 })).headersArray();
                    proxy.conflict = true;
                    const conflicting = await read(entry);
                    assert.throws(() => policy(conflicting, true), /冲突/);
                    proxy.conflict = false;
                    policy(await read(entry), true);
                    policy(await read(proxyOrigin + '/?db=sqlite&embed=1'), false);
                    await page.goto(endpoint);
                    await page.getByLabel('项目数据库').selectOption(driver);
                    await downloadDict(page, page, driver, expected);
                    await loginAndEmbed(browser, entry, driver, expected);
                    if (driver === 'sqlite') await verifyFrames(browser, entry);
                    if (tls) await bridge(proxyOrigin, tls.ca, (origin) => verifyProject(t, { ...market, origin }));
                    else await verifyProject(t, { ...market, origin: proxyOrigin });
                    t.diagnostic(driver + ' 原版后台、独立浏览和命令行均为 ' + expected.sha256);
                } finally {
                    await browser.close();
                    if (proxy.listening) await proxy[Symbol.asyncDispose]();
                    if (site?.listening) await site[Symbol.asyncDispose]();
                }
            },
            { MARKET_FRAME_ANCESTORS: allowed.join(',') },
        );
    });
}
