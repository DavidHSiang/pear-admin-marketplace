import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { run, sha256 } from './market.mjs';
import { button, label, register, withPortal } from './portal.mjs';
import { capture, openReview, staff } from './publishing.mjs';

const cases = [
    { id: 'seabreeze', name: '海风', target: 'admin', label: '后台主题' },
    { id: 'mist', name: '清雾', target: 'frontend', label: '前台主题' },
    { id: 'pine', name: '松林', target: 'both', label: '全站主题' },
];

async function themeBundle(market, visitor, { id, name, target, label }) {
    const cwd = join(market.cwd, id);
    mkdirSync(cwd);
    await visitor.setViewportSize({ width: 960, height: 600 });
    await visitor.goto('/store');
    await visitor.getByRole('heading', { name: '插件市场' }).waitFor();
    await visitor.screenshot({ path: join(cwd, 'preview.png') });
    writeFileSync(
        join(cwd, 'plugin.toml'),
        [
            '[plugin]',
            "id='" + id + "'",
            "kind='theme'",
            "name='" + name + "'",
            "author='梨园'",
            "description='明亮的" + label + "'",
            "version='1.0.0'",
            '[theme]',
            'api=1',
            "target='" + target + "'",
            "entry='theme.json'",
            "preview='preview.png'",
        ].join('\n'),
    );
    const data = {};
    if (target !== 'frontend') data.layout = { navigation: 'side-light' };
    if (target !== 'admin') data.frontend = { layout: { listing: 'magazine' } };
    writeFileSync(join(cwd, 'theme.json'), JSON.stringify(data));
    run('zip', ['-X', '-q', id + '.zip', 'plugin.toml', 'theme.json', 'preview.png'], { cwd, env: market.env });
    return join(cwd, id + '.zip');
}

test(
    'theme submission, review and responsive gallery stay separate from the functional catalog',
    { timeout: 120000 },
    async () => {
        await withPortal(
            async (market) => {
                const visitor = await market.pageFor();
                const before = await visitor.request.get('/marketplace/catalog.json');
                const owner = await market.pageFor();
                await register(market, owner);
                const reviewer = await staff(market, 'reviewer');
                const published = [];
                for (const theme of cases) {
                    const zip = await themeBundle(market, visitor, theme);
                    await owner.goto('/developer');
                    await button(owner, '新建插件').click();
                    await label(owner, '插件类型').selectOption('theme');
                    await label(owner, '主题 ID').fill(theme.id);
                    await label(owner, '主题名称').fill(theme.name);
                    await label(owner, '主题介绍').fill('明亮的' + theme.label);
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
                    await openReview(reviewer, theme.id);
                    await reviewer.getByRole('heading', { name: theme.label + '安装包' }).waitFor();
                    const preview = reviewer.getByRole('img', { name: theme.name + ' 主题预览' });
                    await preview.waitFor();
                    assert.ok(
                        await preview.evaluate(async (img) => {
                            await img.decode();
                            return img.naturalWidth === 960;
                        }),
                    );
                    await capture(reviewer, 'theme-review-' + theme.target);
                    await button(reviewer, '通过并发布').click();
                    await button(reviewer, '确认发布').click();
                    await reviewer.waitForURL('**/reviews');
                    published.push({ workspace, digest: sha256(readFileSync(zip)) });
                }
                assert.deepEqual(
                    await (await visitor.request.get('/marketplace/catalog.json')).body(),
                    await before.body(),
                );
                const { themes } = await (await visitor.request.get('/marketplace/themes.json')).json();
                assert.equal(themes.length, 1);
                assert.equal(themes[0].sha256, published[0].digest);
                assert.ok(!('target' in themes[0]));
                const scoped = await (await visitor.request.get('/marketplace/themes-v2.json')).json();
                assert.equal(scoped.format, 2);
                assert.equal(scoped.themes.length, cases.length);
                for (const [index, theme] of cases.entries()) {
                    const row = scoped.themes.find((entry) => entry.id === theme.id);
                    assert.equal(row.target, theme.target);
                    assert.equal(row.sha256, published[index].digest);
                }
                for (const width of [1440, 360]) {
                    await visitor.setViewportSize({ width, height: 820 });
                    await visitor.goto(width === 360 ? '/marketplace/index.html' : '/store');
                    await visitor.getByRole('link', { name: /主题市场/ }).click();
                    await visitor.getByRole('heading', { name: '海风' }).waitFor();
                    assert.equal(await visitor.evaluate(() => document.documentElement.scrollWidth), width);
                    await capture(visitor, 'theme-gallery-' + width);
                    const filter = visitor.getByRole('combobox', { name: '适用范围' });
                    for (const theme of cases) {
                        await filter.selectOption(theme.target);
                        assert.equal(await visitor.locator('.theme-card').count(), 1);
                        await visitor.getByRole('heading', { name: theme.name }).waitFor();
                        await visitor.locator('.theme-title').getByText(theme.label).waitFor();
                    }
                    await filter.selectOption('admin');
                    await button(visitor, '放大预览 海风').click();
                    await visitor.getByRole('dialog').waitFor();
                    await button(visitor, '关闭预览').click();
                    const download = visitor.waitForEvent('download');
                    await visitor.getByRole('link', { name: '下载 海风 ZIP' }).click();
                    assert.equal(sha256(readFileSync(await (await download).path())), themes[0].sha256);
                    await visitor.getByRole('searchbox').fill('不匹配');
                    await visitor.getByText(/没有匹配的主题/).waitFor();
                }
                await owner.goto(published[0].workspace);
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
