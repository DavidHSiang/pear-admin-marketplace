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
        assert.equal(csrf.status(), 419);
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
