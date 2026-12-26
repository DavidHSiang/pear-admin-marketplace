import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { init, listen, sha256 } from './market.mjs';
import { sql, withPortal } from './portal.mjs';
import { authorWorkspace, publish, revise, staff, submitVersion } from './publishing.mjs';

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
