import { createServer, request } from 'node:http';
import { listen } from './market.mjs';
import { execFile } from 'node:child_process';
import { renameSync } from 'node:fs';
import { promisify } from 'node:util';
import { bundle } from './bundle.mjs';
import {
    saveVersion,
    sql,
    until,
    upload,
    assertPrivate,
    button,
    createPlugin,
    label,
    register,
    withPortal,
} from './portal.mjs';

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { join } from 'node:path';

test('developer-account', { timeout: 240000 }, async () => {
    await withPortal(async (market) => {
        const page = await market.pageFor();
        const visitor = await market.pageFor(360);
        const account = await register(market, page);
        const path = await createPlugin(page);
        const headers = await page.request.get(path);
        assertPrivate(headers.headers());
        const csrf = await page.request.post('/developer/plugins', { data: { name: '不可保存' } });
        assert.equal(csrf.status(), 403);
        assert.equal(csrf.headers()['x-csrf-error'], 'token-mismatch');
        await register(market, visitor, '第二位作者');
        assert.equal((await visitor.request.get(path)).status(), 404);
        assert.ok(await visitor.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1));
        if (process.env.PEAR_EVIDENCE)
            await page.screenshot({ path: join(process.env.PEAR_EVIDENCE, 'workspace.png') });
        await button(page, '退出登录').click();
        await page.waitForURL('**/login');
        await page.goBack();
        await page.waitForURL('**/login');
        assert.equal(await page.getByText('orchard', { exact: true }).count(), 0);
        await label(page, '邮箱').fill(account.email);
        await label(page, '密码').fill(account.password);
        await button(page, '登录').click();
        await page.waitForURL(/\/developer/);
        await page.getByText('orchard', { exact: true }).first().waitFor();
    });
});

async function startVersion(market, page) {
    await register(market, page);
    const path = await createPlugin(page);
    await saveVersion(page);
    const { id, head_revision_id: head } = JSON.parse(
        sql(market, 'select row_to_json(v) from plugin_versions v order by id desc limit 1'),
    );
    assert.equal(sql(market, 'select version from plugin_versions order by id desc limit 1'), '0.1.0');
    return { path, head, base: path + '/versions/' + id + '/revisions' };
}

// An oversized request can be rejected before its first body byte. Do not race 413 with a socket write.
async function overLimit(page, path, limitMiB) {
    const cookies = await page.context().cookies();
    const xsrf = cookies.find((c) => c.name === 'XSRF-TOKEN');
    assert.ok(xsrf);
    return new Promise((resolve, reject) => {
        const req = request(
            new URL(path, page.url()),
            {
                method: 'POST',
                agent: false,
                timeout: 8000,
                headers: {
                    Cookie: cookies.map((c) => c.name + '=' + c.value).join('; '),
                    'X-XSRF-TOKEN': decodeURIComponent(xsrf.value),
                    'Content-Type': 'multipart/form-data; boundary=pear',
                    'Content-Length': limitMiB * 1024 * 1024 + 1,
                    Expect: '100-continue',
                    Accept: 'application/json',
                },
            },
            (res) => {
                res.resume();
                resolve(res.statusCode);
                req.destroy();
            },
        );
        req.once('continue', () => {
            const start =
                '--pear\r\nContent-Disposition: form-data; name="package"; filename="oversize.zip"\r\nContent-Type: application/zip\r\n\r\n';
            const end = '\r\n--pear--\r\n';
            req.write(start);
            let pending = limitMiB * 1024 * 1024 + 1 - start.length - end.length;
            const chunk = Buffer.alloc(64 * 1024);
            function write() {
                if (req.destroyed) return;
                if (pending <= chunk.length) {
                    req.write(chunk.subarray(0, pending));
                    req.end(end);
                    return;
                }
                pending -= chunk.length;
                req.write(chunk, () => setImmediate(write));
            }
            setTimeout(write, 150);
        });
        req.once('timeout', () => req.destroy(Error('未收到超限请求响应')));
        req.once('error', reject);
        req.flushHeaders();
    });
}

async function postForm(page, url, multipart) {
    const cookie = (await page.context().cookies()).find((c) => c.name === 'XSRF-TOKEN');
    assert.ok(cookie, '缺少 CSRF Cookie');
    return page.request.post(url, {
        ...(Object.keys(multipart).length ? { multipart } : { data: {} }),
        headers: { 'X-XSRF-TOKEN': decodeURIComponent(cookie.value), Accept: 'application/json' },
        maxRedirects: 0,
        timeout: 90000,
    });
}
const revision = (market) =>
    JSON.parse(sql(market, 'select row_to_json(r) from plugin_revisions r order by id desc limit 1'));
const state = (market, next) =>
    until(
        () => {
            const row = revision(market);
            if (next === 'ready' && row.state === 'invalid') assert.fail(JSON.stringify(row.validation_report));
            return row.state === next;
        },
        '未进入 ' + next,
        35000,
    );

test('developer-worker', { timeout: 240000 }, async () => {
    await withPortal(async (market) => {
        const page = await market.pageFor();
        const { base, head } = await startVersion(market, page);
        const zip = bundle(market);
        await market.stopWorker();
        await upload(page, zip);
        await state(market, 'pending');
        await until(() => sql(market, 'select count(*) from jobs') === '1', '未实际派发任务');
        const key = sql(market, 'select private_key from revision_variants order by id desc limit 1');
        const file = join(market.service.MARKET_STORAGE, 'quarantine', key);
        renameSync(file, file + '.offline');
        await market.startWorker();
        await until(
            () => sql(market, 'select count(*) from jobs where attempts>0 and reserved_at is null') === '1',
            '未触发 IO 重试',
        );
        renameSync(file + '.offline', file);
        await state(market, 'ready');
        const rev = revision(market);
        assert.equal(rev.validation_report.ok, true);
        assert.equal(rev.parent_revision_id, head);
        assert.equal(
            (await page.request.get('/marketplace/packages/sqlite/orchard-' + zip.sha + '.zip')).status(),
            404,
        );
        assert.ok(
            !JSON.stringify(await (await page.request.get('/marketplace/catalog.json')).json()).includes('orchard'),
        );
        await market.stopWorker();
        const update = { revision_id: String(rev.id), keep: 'sqlite', changelog: '追加说明' };
        const race = await Promise.all([postForm(page, base, update), postForm(page, base, update)]);
        assert.ok(race.every((r) => [302, 303, 422].includes(r.status())));
        assert.equal(race.filter((r) => [302, 303].includes(r.status())).length, 1);
        assert.equal(sql(market, 'select count(*) from plugin_revisions'), '3');
        const current = revision(market);
        assert.equal(current.state, 'pending');
        // Simulate a lost push after the application transaction has committed.
        sql(
            market,
            "delete from jobs; update plugin_revisions set next_dispatch_at=next_dispatch_at-interval '20 minutes' where state='pending'",
        );
        const dispatch = async () =>
            promisify(execFile)(market.binary, ['marketplace:redispatch'], { cwd: market.cwd, env: market.service });
        await Promise.all([dispatch(), dispatch()]);
        assert.equal(revision(market).dispatch_generation, current.dispatch_generation + 1);
        assert.equal(sql(market, 'select count(*) from jobs'), '1');
        await market.startWorker();
        await state(market, 'ready');
        const submit = base + '/' + current.id + '/submissions';
        const submissions = await Promise.all([postForm(page, submit, {}), postForm(page, submit, {})]);
        assert.ok(
            submissions.every((r) => [302, 303].includes(r.status())),
            '提交响应 ' + submissions.map((r) => r.status()),
        );
        assert.equal(revision(market).state, 'submitted');
        assert.equal(sql(market, 'select count(*) from submission_events'), '1');
    });
});

test('developer-form-limits', { timeout: 300000 }, async () => {
    await withPortal(async (market) => {
        const page = await market.pageFor(360);
        const { base, head } = await startVersion(market, page);
        const zip = bundle(market, 'orchard', '0.1.0', true);
        const send = (url, bytes) =>
            postForm(page, url, {
                revision_id: String(head),
                driver: 'sqlite',
                package: { name: zip.name, mimeType: 'application/zip', buffer: bytes },
            });
        assert.equal(await overLimit(page, '/developer/plugins', 16), 413);
        assert.equal(await overLimit(page, base, 65), 413);
        assert.equal((await send(base, Buffer.alloc(64 * 1024 * 1024 + 1))).status(), 422);
        assert.equal(revision(market).id, head);
        const result = await send(base, zip.bytes);
        assert.ok([302, 303].includes(result.status()), '上传应重定向，收到 ' + result.status());
        await state(market, 'ready');
        assert.equal(sql(market, 'select size from revision_variants'), '67108864');
    });
});

test('developer-submit via upload proxy', { timeout: 300000 }, async () => {
    await withPortal(async (market) => {
        const page = await market.pageFor(360);
        await page.goto('/');
        await page.getByRole('link', { name: '开发者中心' }).click();
        await page.waitForURL('**/login');
        const { base, head } = await startVersion(market, page);
        const zip = bundle(market, 'orchard', '0.1.0', true);
        const send = (url, bytes) =>
            postForm(page, url, {
                revision_id: String(head),
                driver: 'sqlite',
                package: { name: zip.name, mimeType: 'application/zip', buffer: bytes },
            });
        const upstream = new URL(market.origin);
        const server = createServer((req, res) => {
            const size = Number(req.headers['content-length']);
            const limit = req.url === base ? 65 : 16;
            if (req.method !== 'POST' || !Number.isFinite(size) || size > limit * 1024 * 1024) {
                req.resume();
                req.on('end', () => res.writeHead(413, { 'x-limit': 'proxy' }).end());
                return;
            }
            const out = request(
                upstream,
                { method: 'POST', path: req.url, headers: { ...req.headers, host: upstream.host } },
                (response) => {
                    res.writeHead(response.statusCode, response.rawHeaders);
                    response.pipe(res);
                },
            );
            out.on('error', () => res.writeHead(502).end());
            req.pipe(out);
        });
        try {
            const port = await listen(server);
            const proxy = 'http://127.0.0.1:' + port;
            const large = await send(proxy + base, Buffer.alloc(65 * 1024 * 1024));
            assert.equal(large.status(), 413);
            assert.equal(large.headers()['x-limit'], 'proxy');
            assert.equal((await send(proxy + '/developer/plugins', Buffer.alloc(17 * 1024 * 1024))).status(), 413);
            assert.equal((await send(proxy + base, Buffer.alloc(zip.bytes.length + 1))).status(), 422);
            assert.equal(revision(market).id, head);
            const result = await send(proxy + base, zip.bytes);
            assert.ok([302, 303].includes(result.status()), '合法包经代理上传未成功 ' + result.status());
            await state(market, 'ready');
            await page.reload();
            await button(page, '提交审核').waitFor();
            assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1));
            await button(page, '提交审核').press('Enter');
            await state(market, 'submitted');
            const previous = revision(market);
            sql(
                market,
                "update plugin_revisions set state='returned',return_reason='请补充安装说明' where state='submitted'",
            );
            await page.reload();
            await page.getByText('请补充安装说明', { exact: true }).first().waitFor();
            await label(page, '更新说明').fill('补充安装说明');
            await button(page, '新建修订').click();
            await state(market, 'ready');
            await page.reload();
            await button(page, '提交审核').click();
            await state(market, 'submitted');
            assert.equal(revision(market).parent_revision_id, previous.id);
            assert.equal(
                sql(
                    market,
                    "select count(*) from plugin_revisions where state='returned' and return_reason='请补充安装说明'",
                ),
                '1',
            );
            assert.equal(sql(market, 'select count(*) from submission_events'), '2');
        } finally {
            await server[Symbol.asyncDispose]();
        }
    });
});

test('version editor keeps focus after immediate navigation to the next field', { timeout: 120000 }, async () => {
    await withPortal(async (market) => {
        const page = await market.pageFor();
        await register(market, page);
        await createPlugin(page);
        await button(page, '新建版本').evaluate((trigger) => {
            return new Promise((resolve) => {
                const observer = new MutationObserver(() => {
                    const notes = document.getElementById('changelog');
                    if (!notes) return;
                    observer.disconnect();
                    notes.focus();
                    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
                });
                observer.observe(document.body, { subtree: true, childList: true });
                trigger.click();
            });
        });
        await page.keyboard.insertText('更新说明');
        assert.equal(await label(page, '更新说明').inputValue(), '更新说明');
        assert.equal(await label(page, '版本号').inputValue(), '');
    });
});
