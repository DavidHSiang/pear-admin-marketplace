import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { bundle } from './bundle.mjs';
import { run, sha256 } from './market.mjs';
import { button, label, register, saveVersion, upload, withPortal } from './portal.mjs';
import { openReview, staff, submitVersion } from './publishing.mjs';

async function freeOnly(page) {
    await button(page, '新建插件').click();
    await label(page, '插件 ID').waitFor();
    assert.equal(await page.getByRole('radio').count(), 0);
    assert.equal(await page.locator('input[name="price_cents"]').count(), 0);
    assert.equal(await page.getByRole('link', { name: '个人插件库' }).count(), 0);
    assert.equal((await page.request.get('/developer/library')).status(), 404);
}

function changeRole(market, id, role) {
    run(
        market.binary,
        ['marketplace:role', String(id), role, '--actor', 'local-admin', '--reason', '验证发布权限变更'],
        { cwd: market.cwd, env: market.service },
    );
}

async function create(page, key, paid = false) {
    await button(page, '新建插件').click();
    await label(page, '插件 ID').fill(key);
    await label(page, '插件名称').fill(key);
    await label(page, '插件介绍').fill(key + ' 示例页面');
    if (paid) {
        await page.getByRole('radio', { name: '官方付费' }).check();
        await label(page, '售价（人民币元）').fill('12.09');
    } else {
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
            const account = await register(market, owner);
            await freeOnly(owner);
            const reviewer = await staff(market, 'reviewer');
            await freeOnly(reviewer);
            await freeOnly(await staff(market, 'operator'));

            changeRole(market, account.id, 'official');
            await owner.goto('/developer/plugins');
            const zip = bundle(market, 'personaltools');
            const privateWorkspace = await create(owner, zip.key);
            await saveVersion(owner);
            await upload(owner, zip);
            await button(owner, '存入个人库').click({ timeout: 30000 });
            await owner.getByText('已存入个人库', { exact: true }).first().waitFor();
            assert.equal(await button(owner, '提交审核').count(), 0);
            await owner.getByRole('link', { name: '个人插件库', exact: true }).click();
            const download = owner.getByRole('link', { name: /下载 personaltools · SQLite ZIP/ });
            const [file] = await Promise.all([owner.waitForEvent('download'), download.click()]);
            assert.equal(sha256(readFileSync(await file.path())), zip.sha);
            const anotherOfficial = await staff(market, 'official');
            assert.equal((await anotherOfficial.request.get(file.url())).status(), 404);
            assert.equal((await anotherOfficial.request.get(privateWorkspace)).status(), 404);
            const otherLibrary = await anotherOfficial.request.get('/developer/library');
            assert.equal(otherLibrary.status(), 200);
            assert.ok(!(await otherLibrary.text()).includes(zip.key));
            assert.equal((await reviewer.request.get(file.url())).status(), 404);
            for (const path of ['/reviews', '/store', '/marketplace/index.html']) {
                const response = await reviewer.request.get(path);
                assert.equal(response.status(), 200);
                assert.ok(!(await response.text()).includes(zip.key));
            }

            await owner.goto('/developer/plugins');
            const key = 'officialtools';
            const workspace = await create(owner, key, true);
            await submitVersion(market, { author: owner, key, workspace }, '0.1.0');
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

            await owner.goto(workspace);
            owner.once('dialog', (dialog) => dialog.accept());
            await button(owner, '下架').click();
            await button(owner, '上架').waitFor();
            assert.equal((await visitor.request.get(detail)).status(), 404);
            assert.equal((await visitor.request.get(standalone)).status(), 404);
            await button(owner, '上架').click();
            await button(owner, '下架').waitFor();
            assert.equal((await visitor.request.get(detail)).status(), 200);
            assert.equal((await visitor.request.get(standalone)).status(), 200);

            changeRole(market, account.id, 'developer');
            await owner.goto(workspace);
            await owner.getByText('仅可查看').waitFor();
            assert.equal(await button(owner, '编辑资料').count(), 0);
            assert.equal(await button(owner, '新建版本').count(), 0);
            assert.equal(await owner.getByText(zip.key, { exact: true }).count(), 0);
            assert.equal((await owner.request.get(privateWorkspace)).status(), 404);
            assert.equal((await owner.request.get(file.url())).status(), 404);
            await owner.getByRole('link', { name: '个人插件库', exact: true }).click();
            await owner.getByRole('heading', { name: key, exact: true }).waitFor();
            assert.equal(await owner.getByRole('heading', { name: zip.key, exact: true }).count(), 0);
            assert.equal((await visitor.request.get(detail)).status(), 404);
        },
        { MARKET_SITE_MODE: 'true' },
    );
});
