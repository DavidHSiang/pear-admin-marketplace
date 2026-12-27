import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { bundle } from './bundle.mjs';
import { sha256 } from './market.mjs';
import { button, label, register, saveVersion, upload, withPortal } from './portal.mjs';
import { openReview, staff, submitVersion } from './publishing.mjs';

async function create(page, key, paid = false) {
    await button(page, '新建插件').click();
    await label(page, '插件 ID').fill(key);
    await label(page, '插件名称').fill(key);
    await label(page, '插件介绍').fill(key + ' 示例页面');
    const option = page.getByRole('radio', { name: '官方付费' });
    if (paid) {
        await option.check();
        await label(page, '售价（人民币元）').fill('12.09');
    } else {
        assert.equal(await option.count(), 0);
        await page.getByRole('radio', { name: '私有' }).check();
    }
    await button(page, '保存草稿').click();
    await page.waitForURL(/\/developer\/plugins\/\d+$/);
    return new URL(page.url()).pathname;
}

test('private library and official listings stay outside the free catalog', { timeout: 120000 }, async () => {
    await withPortal(
        async (market) => {
            const owner = await market.pageFor();
            await register(market, owner);
            const zip = bundle(market, 'personaltools');
            await create(owner, zip.key);
            await saveVersion(owner);
            await upload(owner, zip);
            await button(owner, '存入个人库').click({ timeout: 30000 });
            await owner.getByText('已存入个人库', { exact: true }).first().waitFor();
            assert.equal(await button(owner, '提交审核').count(), 0);
            await owner.getByRole('link', { name: '个人插件库', exact: true }).click();
            const download = owner.getByRole('link', { name: /下载 personaltools · SQLite ZIP/ });
            const [file] = await Promise.all([owner.waitForEvent('download'), download.click()]);
            assert.equal(sha256(readFileSync(await file.path())), zip.sha);
            const reviewer = await staff(market, 'reviewer');
            assert.equal((await reviewer.request.get(file.url())).status(), 404);
            for (const path of ['/developer/library', '/reviews', '/store', '/marketplace/index.html']) {
                const response = await reviewer.request.get(path);
                assert.equal(response.status(), 200);
                assert.ok(!(await response.text()).includes(zip.key));
            }

            const author = await staff(market, 'official');
            const key = 'officialtools';
            const workspace = await create(author, key, true);
            await submitVersion(market, { author, key, workspace }, '0.1.0');
            await openReview(reviewer, key);
            await reviewer.getByText(/官方付费 · .*12\.09/).waitFor();
            await button(reviewer, '通过并发布').click();
            await button(reviewer, '确认发布').click();
            await reviewer.waitForURL('**/reviews');
            const visitor = await market.pageFor(360);
            const detail = '/store/plugins/' + key;
            await visitor.goto('/store');
            await visitor.locator('a[data-plugin-id="' + key + '"]').click();
            await visitor.getByText('暂未开放购买').waitFor();
            assert.equal(await visitor.locator('a[download],a[data-download]').count(), 0);
            assert.match(await visitor.locator('.offer-price').innerText(), /12\.09/);
            const catalog = await visitor.request.get('/marketplace/catalog.json');
            assert.equal(catalog.status(), 200);
            assert.doesNotMatch(await catalog.text(), /personaltools|officialtools/);

            const standalone = '/marketplace/plugins/' + key;
            await visitor.goto('/marketplace/index.html');
            await visitor.getByRole('link', { name: key, exact: true }).click();
            await visitor.getByText('暂未开放购买').waitFor();
            assert.equal(new URL(visitor.url()).pathname, standalone);
            const embed = await visitor.request.get('/marketplace/index.html?embed=1&db=sqlite');
            assert.equal(embed.status(), 200);
            assert.doesNotMatch(await embed.text(), /personaltools|officialtools/);

            await author.goto(workspace);
            author.once('dialog', (dialog) => dialog.accept());
            await button(author, '下架').click();
            await button(author, '上架').waitFor();
            assert.equal((await visitor.request.get(detail)).status(), 404);
            assert.equal((await visitor.request.get(standalone)).status(), 404);
            await button(author, '上架').click();
            await button(author, '下架').waitFor();
            assert.equal((await visitor.request.get(detail)).status(), 200);
            assert.equal((await visitor.request.get(standalone)).status(), 200);
        },
        { MARKET_SITE_MODE: 'true' },
    );
});
