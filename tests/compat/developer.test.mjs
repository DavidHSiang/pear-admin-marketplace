import { execFile } from 'node:child_process';
import { renameSync } from 'node:fs';
import { promisify } from 'node:util';
import { bundle } from './bundle.mjs';
import { saveVersion, sql, until, upload } from './portal.mjs';

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { join } from 'node:path';
import { assertPrivate, button, createPlugin, label, register, withPortal } from './portal.mjs';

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
    return { path, head, base: path + '/versions/' + id + '/revisions' };
}

async function postForm(page, url, multipart) {
    const cookie = (await page.context().cookies()).find((c) => c.name === 'XSRF-TOKEN');
    assert.ok(cookie, '缺少 CSRF Cookie');
    return page.request.post(url, {
        multipart,
        headers: { 'X-XSRF-TOKEN': decodeURIComponent(cookie.value), Accept: 'application/json' },
        maxRedirects: 0,
        timeout: 90000,
    });
}
const revision = (market) =>
    JSON.parse(sql(market, 'select row_to_json(r) from plugin_revisions r order by id desc limit 1'));
const state = (market, next) => until(() => revision(market).state === next, '未进入 ' + next, 60000);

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
        assert.equal(race.filter((r) => [302, 303].includes(r.status())).length, 1);
        assert.equal(sql(market, 'select count(*) from plugin_revisions'), '3');
        const current = revision(market);
        assert.equal(current.state, 'pending');
        // Simulate a lost push after the application transaction has committed.
        sql(
            market,
            "delete from jobs; update plugin_revisions set next_dispatch_at=now()-interval '1 minute' where state='pending'",
        );
        const dispatch = async () =>
            promisify(execFile)(market.binary, ['marketplace:redispatch'], { cwd: market.cwd, env: market.service });
        await Promise.all([dispatch(), dispatch()]);
        assert.equal(revision(market).dispatch_generation, current.dispatch_generation + 1);
        assert.equal(sql(market, 'select count(*) from jobs'), '1');
        await market.startWorker();
        await state(market, 'ready');
        const submit = base + '/' + current.id + '/submissions';
        await Promise.all([postForm(page, submit, {}), postForm(page, submit, {})]);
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
        assert.equal((await send('/developer/plugins', Buffer.alloc(17 * 1024 * 1024))).status(), 413);
        assert.equal((await send(base, Buffer.alloc(65 * 1024 * 1024))).status(), 413);
        assert.equal((await send(base, Buffer.alloc(64 * 1024 * 1024 + 1))).status(), 422);
        assert.equal(revision(market).id, head);
        const result = await send(base, zip.bytes);
        assert.ok([302, 303].includes(result.status()), '上传应重定向，收到 ' + result.status());
        await state(market, 'ready');
        assert.equal(sql(market, 'select size from revision_variants'), '67108864');
    });
});
