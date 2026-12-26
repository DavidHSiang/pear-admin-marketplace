import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { init, listen, sha256 } from './market.mjs';
import { assertPrivate, button, sql, withPortal } from './portal.mjs';
import {
    authorWorkspace,
    openReview,
    capture,
    removePackage,
    publish,
    revise,
    staff,
    submitVersion,
} from './publishing.mjs';

async function browserDownload(page, root, zip, url) {
    await root.getByRole('link', { name: zip.key, exact: true }).first().click();
    await root.getByRole('heading', { name: zip.key, level: 1 }).waitFor();
    await root.getByText(zip.version, { exact: true }).first().waitFor();
    const link = root.getByRole('link', { name: '下载 ZIP · ' + zip.key + ' · SQLite' });
    const [download] = await Promise.all([page.waitForEvent('download'), link.click()]);
    assert.equal(download.url(), url);
    assert.equal(sha256(readFileSync(await download.path())), zip.sha);
}

test('published-revision across website, iframe and original CLI', { timeout: 300000 }, async (t) => {
    const server = createServer((_, res) =>
        res.writeHead(200, { 'content-type': 'text/html' }).end('<body>Host</body>'),
    );
    const host = 'http://localhost:' + (await listen(server));
    try {
        await withPortal(
            async (market) => {
                const context = await authorWorkspace(market);
                const { author, key } = context;
                assert.equal((await author.request.get('/reviews')).status(), 403);
                const zip = await submitVersion(market, context, '0.1.0');
                const reviewer = await staff(market, 'reviewer');
                await revise(reviewer, context);
                const path = await publish(market, reviewer, zip);
                const entry = market.origin + '/marketplace/index.html?db=sqlite';
                const url = market.origin + path;
                const site = await market.pageFor();
                await site.goto(entry);
                await browserDownload(site, site, zip, url);
                const embedded = await market.pageFor();
                await embedded.goto(host);
                await embedded.evaluate((src) => {
                    const frame = document.createElement('iframe');
                    frame.src = src;
                    frame.width = '800';
                    frame.height = '710';
                    document.body.appendChild(frame);
                }, entry + '&embed=1');
                await browserDownload(embedded, embedded.frameLocator('iframe'), zip, url);
                const response = await init(market, key);
                assert.equal(response.code, 0, '原版 CLI 未安装刚发布的独立插件');
                assert.equal(response.requests.at(-1)?.path, path);
                assert.equal(response.requests.at(-1)?.sha256, zip.sha);
                assert.deepEqual(JSON.parse(readFileSync(join(market.target, 'plugins/enabled.json'))), [key]);
                assert.match(
                    readFileSync(join(market.target, 'plugins', key, 'plugin.toml'), 'utf8'),
                    /version = "0\.1\.0"/,
                );
                t.diagnostic('三端一致 ' + path + ' ' + zip.sha);
                const next = await submitVersion(market, context, '0.2.0');
                const nextPath = await publish(market, reviewer, next);
                assert.notEqual(path, nextPath);
                const stats = await author.goto('/statistics?plugin=orchard');
                assertPrivate(stats.headers());
                await author.getByRole('cell', { name: 'orchard', exact: true }).waitFor();
                await reviewer.goto('/statistics?plugin=orchard');
                await reviewer.getByText('暂无下载请求', { exact: true }).waitFor();
                await capture(author, 'author-counts');
                assert.equal(
                    sha256(Buffer.from(await (await fetch(url, { redirect: 'error' })).arrayBuffer())),
                    zip.sha,
                );
                assert.equal(sql(market, "select count(*) from plugin_revisions where state='published'"), '2');
            },
            { MARKET_FRAME_ANCESTORS: host },
        );
    } finally {
        await server[Symbol.asyncDispose]();
    }
});

test('operations count concurrent GETs and remove paths', { timeout: 180000 }, async () => {
    await withPortal(async (market) => {
        const operator = await staff(market, 'operator');
        const path = '/marketplace/packages/sqlite/dict-2.0.0-sqlite.zip';
        const url = market.origin + path;
        const attempts = 12;
        const responses = await Promise.all(
            Array.from({ length: attempts }, async () => {
                const response = await fetch(url, { redirect: 'error' });
                assert.equal(response.status, 200);
                return sha256(Buffer.from(await response.arrayBuffer()));
            }),
        );
        assert.equal(new Set(responses).size, 1);
        assert.equal((await fetch(url, { method: 'HEAD' })).status, 200);
        const getCount = () => Number(sql(market, 'select coalesce(sum(requests),0) from download_counts'));
        assert.equal(getCount(), attempts);
        await operator.goto('/statistics?plugin=dict&driver=sqlite');
        await operator.getByRole('cell', { name: String(attempts), exact: true }).waitFor();
        await capture(operator, 'operator-counts');
        await removePackage(operator, path);
        for (const method of ['HEAD', 'GET']) {
            const gone = await fetch(url, { method });
            assert.equal(gone.status, 410);
            assert.ok(gone.headers.get('cache-control').includes('no-store'));
        }
        assert.equal(getCount(), attempts);
        assert.equal(sql(market, 'select count(*) from disable_events'), '1');
        await capture(operator, 'audit-after-removal');
    });
});

test(
    'two independent reviewers can publish only one candidate for the same generation',
    { timeout: 180000 },
    async () => {
        await withPortal(async (market) => {
            const first = await authorWorkspace(market, 'harvest');
            await submitVersion(market, first, '0.1.0');
            const second = await authorWorkspace(market, 'orchard');
            await submitVersion(market, second, '0.1.0');
            const reviewers = [await staff(market, 'reviewer'), await staff(market, 'reviewer')];
            await Promise.all(
                reviewers.map(async (page, i) => {
                    await openReview(page, i ? 'orchard' : 'harvest');
                    await button(page, '通过并发布').click();
                    await button(page, '确认发布').waitFor();
                }),
            );
            const generation = () => Number(sql(market, 'select generation from current_snapshot'));
            const before = generation();
            await Promise.all(
                reviewers.map(async (page) => {
                    const [reply] = await Promise.all([
                        page.waitForResponse(
                            (res) => res.request().method() === 'POST' && res.url().endsWith('/publications'),
                        ),
                        button(page, '确认发布').click(),
                    ]);
                    assert.ok([302, 303].includes(reply.status()), '不应出现服务器错误 ' + reply.status());
                }),
            );
            assert.equal(generation(), before + 1);
            assert.equal(sql(market, "select count(*) from plugin_revisions where state='published'"), '1');
            assert.equal(sql(market, "select count(*) from plugin_revisions where state='submitted'"), '1');
            assert.equal(sql(market, "select count(*) from audit_events where action='published'"), '1');
            const catalog = await (await fetch(market.origin + '/marketplace/catalog.json')).json();
            assert.equal(catalog.plugins.filter((item) => ['orchard', 'harvest'].includes(item.id)).length, 1);
        });
    },
);
