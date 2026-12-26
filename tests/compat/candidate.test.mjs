import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { chromium } from 'playwright-core';
import { verifyMarket } from '../../tools/verify-market.mjs';
import { bridge, candidate } from './candidate.mjs';
import { archive, withMarket } from './market.mjs';
import { wizard } from './wizard.mjs';

test('本机 HTTPS 候选环境逐包核对，错误头与路径改写均阻止切换', { timeout: 300000 }, async (t) => {
    await withMarket('sqlite', (market) =>
        candidate(market, async ({ origin, ca, server, paths, spki }) => {
            const compare = () => verifyMarket({ origin, archive, ca });
            server.badHeaders = true;
            await assert.rejects(compare, /catalog\.json/);
            server.badHeaders = false;
            server.rewrite = true;
            await assert.rejects(compare, /\.zip/);
            server.rewrite = false;
            paths.length = 0;
            const { plugins, packages: count, files } = await compare();
            assert.equal(plugins, 10);
            assert.equal(count, 31);
            assert.deepEqual(
                paths.slice().sort((a, b) => a.localeCompare(b)),
                files.map((file) => file.path).sort((a, b) => a.localeCompare(b)),
            );
            t.diagnostic('HTTPS matched 10 plugins, 31 ZIPs and original catalog');
            const browser = await chromium.launch({ args: ['--ignore-certificate-errors-spki-list=' + spki] });
            try {
                const site = await browser.newPage();
                await site.goto(origin + '/marketplace/index.html');
                await site.getByLabel('项目数据库').selectOption('sqlite');
                await site.getByRole('link', { name: '数据字典', exact: true }).click();
                const link = site.getByRole('link', { name: '下载 ZIP · 数据字典 · SQLite', exact: true });
                assert.equal(
                    new URL(await link.getAttribute('href'), site.url()).href,
                    origin + market.expected.requests[1].path,
                );
                paths.length = 0;
                await bridge(origin, ca, async (url) => {
                    const client = await wizard(market, browser, { origin: url });
                    try {
                        if (process.env.PEAR_EVIDENCE)
                            await client.page.screenshot({
                                path: join(process.env.PEAR_EVIDENCE, 'candidate-wizard.png'),
                            });
                        await client.submit();
                    } finally {
                        await client.close();
                    }
                });
                assert.deepEqual(
                    paths,
                    market.expected.requests.map((f) => f.path),
                );
                for (const [path, bytes] of market.expected.files)
                    assert.deepEqual(readFileSync(join(market.target, 'plugins', 'dict', path)), bytes);
                t.diagnostic('v2.2.0 Chromium wizard via local CA bridge ' + market.expected.requests[1].sha256);
            } finally {
                await browser.close();
            }
        }),
    );
});
