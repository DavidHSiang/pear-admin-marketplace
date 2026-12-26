import assert from 'node:assert/strict';
import { renameSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { chromium } from 'playwright-core';
import { withMarket } from './market.mjs';

test('website history restores the selected card and never restores a stale download', () =>
    withMarket(
        'sqlite',
        async ({ origin, service }) => {
            const browser = await chromium.launch();
            try {
                const page = await browser.newPage({
                    baseURL: origin,
                    locale: 'zh-CN',
                    viewport: { width: 360, height: 700 },
                });
                page.setDefaultTimeout(7500);
                const errors = [];
                page.on('pageerror', (error) => errors.push(error.message));
                await page.goto('/store?db=mysql&category=business&embed=1&redirect=/login');
                const card = page.locator('a[data-plugin-id="giftManager"]');
                await card.focus();
                const top = await page.evaluate(() => scrollY);
                assert.ok(top > 0);
                await card.press('Enter');
                await page.locator('a[data-download]').waitFor();
                assert.equal(page.url(), origin + '/store/plugins/giftManager?category=business&db=mysql');
                assert.equal(
                    await page.locator('a[data-download]').getAttribute('href'),
                    '/marketplace/packages/mysql/giftManager-2.0.0-mysql.zip',
                );
                await page.goBack();
                await page.locator('a[data-plugin-id="giftManager"]:focus').waitFor();
                assert.equal(await page.evaluate(() => scrollY), top);

                const head = join(service.MARKET_DISABLE_DIR, 'head.json');
                const offline = head + '.offline';
                renameSync(head, offline);
                try {
                    await page.goForward();
                    await page.getByRole('button', { name: '重试' }).waitFor();
                    assert.equal(await page.locator('[download]').count(), 0);
                } finally {
                    renameSync(offline, head);
                }
                await page.getByRole('button', { name: '重试' }).click();
                await page.locator('a[data-download]').waitFor();
                await page.locator('a[data-back]').click();
                await card.waitFor();
                assert.equal(await page.locator('select[name=db]').inputValue(), 'mysql');
                assert.deepEqual(errors, []);
            } finally {
                await browser.close();
            }
        },
        { MARKET_SITE_MODE: 'true' },
    ));
