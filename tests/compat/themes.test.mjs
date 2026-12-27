import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { run, sha256 } from './market.mjs';
import { button, label, register, withPortal } from './portal.mjs';
import { capture, openReview, staff } from './publishing.mjs';

async function themeBundle(market, visitor) {
    const cwd = join(market.cwd, 'theme');
    mkdirSync(cwd);
    await visitor.setViewportSize({ width: 960, height: 600 });
    await visitor.goto('/store');
    await visitor.getByRole('heading', { name: '插件市场' }).waitFor();
    await visitor.screenshot({ path: join(cwd, 'preview.png') });
    writeFileSync(
        join(cwd, 'plugin.toml'),
        [
            '[plugin]',
            "id='seabreeze'",
            "kind='theme'",
            "name='海风'",
            "author='梨园'",
            "description='明亮的后台主题'",
            "version='1.0.0'",
            '[theme]',
            'api=1',
            "target='admin'",
            "entry='theme.json'",
            "preview='preview.png'",
        ].join('\n'),
    );
    writeFileSync(join(cwd, 'theme.json'), JSON.stringify({ layout: { navigation: 'side-light' } }));
    run('zip', ['-X', '-q', 'seabreeze.zip', 'plugin.toml', 'theme.json', 'preview.png'], { cwd, env: market.env });
    return join(cwd, 'seabreeze.zip');
}

test(
    'theme submission, review and responsive gallery stay separate from the functional catalog',
    { timeout: 120000 },
    async () => {
        await withPortal(
            async (market) => {
                const visitor = await market.pageFor();
                const zip = await themeBundle(market, visitor);
                const before = await visitor.request.get('/marketplace/catalog.json');
                const owner = await market.pageFor();
                await register(market, owner);
                await button(owner, '新建插件').click();
                await label(owner, '插件类型').selectOption('theme');
                await label(owner, '主题 ID').fill('seabreeze');
                await label(owner, '主题名称').fill('海风');
                await label(owner, '主题介绍').fill('明亮的后台主题');
                assert.equal(await label(owner, '默认启用').count(), 0);
                await button(owner, '保存草稿').click();
                await owner.waitForURL(/\/developer\/plugins\/\d+$/);
                const workspace = owner.url();
                await button(owner, '新建版本').click();
                await label(owner, '版本号').fill('1.0.0');
                await button(owner, '保存版本').click();
                await label(owner, '主题包').setInputFiles(zip);
                assert.equal(await owner.locator('input[type=file]').count(), 1);
                await button(owner, '上传并校验').click();
                await button(owner, '提交审核').waitFor({ timeout: 35000 });
                await owner.locator('.theme-preview').first().waitFor();
                await button(owner, '提交审核').click();
                await owner.getByText('待审核', { exact: true }).first().waitFor();
                const reviewer = await staff(market, 'reviewer');
                await openReview(reviewer, 'seabreeze');
                const preview = reviewer.getByRole('img', { name: '海风 主题预览' });
                await preview.waitFor();
                assert.ok(
                    await preview.evaluate(async (img) => {
                        await img.decode();
                        return img.naturalWidth === 960;
                    }),
                );
                await capture(reviewer, 'theme-review');
                await button(reviewer, '通过并发布').click();
                await button(reviewer, '确认发布').click();
                await reviewer.waitForURL('**/reviews');
                assert.deepEqual(
                    await (await visitor.request.get('/marketplace/catalog.json')).body(),
                    await before.body(),
                );
                const { themes } = await (await visitor.request.get('/marketplace/themes.json')).json();
                assert.equal(themes.length, 1);
                assert.equal(themes[0].sha256, sha256(readFileSync(zip)));
                for (const width of [1440, 360]) {
                    await visitor.setViewportSize({ width, height: 820 });
                    await visitor.goto(width === 360 ? '/marketplace/index.html' : '/store');
                    await visitor.getByRole('link', { name: /主题市场/ }).click();
                    await visitor.getByRole('heading', { name: '海风' }).waitFor();
                    assert.equal(await visitor.evaluate(() => document.documentElement.scrollWidth), width);
                    await capture(visitor, 'theme-gallery-' + width);
                    await button(visitor, '放大预览 海风').click();
                    await visitor.getByRole('dialog').waitFor();
                    await button(visitor, '关闭预览').click();
                    const download = visitor.waitForEvent('download');
                    await visitor.getByRole('link', { name: '下载 海风 ZIP' }).click();
                    assert.equal(sha256(readFileSync(await (await download).path())), themes[0].sha256);
                    await visitor.getByRole('searchbox').fill('不匹配');
                    await visitor.getByText(/没有匹配的主题/).waitFor();
                }
                await owner.goto(workspace);
                owner.once('dialog', (dialog) => dialog.accept());
                await button(owner, '下架').click();
                await button(owner, '上架').waitFor();
                assert.equal((await visitor.request.get('/marketplace/' + themes[0].file)).status(), 410);
                assert.equal((await visitor.request.get('/marketplace/' + themes[0].preview)).status(), 404);
            },
            { MARKET_SITE_MODE: 'true' },
        );
    },
);
