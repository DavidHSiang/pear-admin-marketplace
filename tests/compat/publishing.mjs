import assert from 'node:assert/strict';
import { join } from 'node:path';
import { bundle } from './bundle.mjs';
import { run } from './market.mjs';
import { assertPrivate, button, createPlugin, label, register, saveVersion, sql, until, upload } from './portal.mjs';

export async function capture(page, name) {
    if (process.env.PEAR_EVIDENCE)
        await page.screenshot({ path: join(process.env.PEAR_EVIDENCE, name + '.png'), fullPage: true });
}

export async function staff(market, role) {
    const page = await market.pageFor();
    const account = await register(market, page, role === 'reviewer' ? '测试审核员' : '测试运营');
    run(
        market.binary,
        ['marketplace:role', String(account.id), role, '--actor', 'local-admin', '--reason', '隔离验收'],
        { cwd: market.cwd, env: market.service },
    );
    await page.reload();
    return page;
}

export async function authorWorkspace(market, key = 'orchard') {
    const author = await market.pageFor();
    await register(market, author);
    const workspace = await createPlugin(author, key);
    return { author, workspace, key };
}

export async function submitVersion(market, context, version) {
    const { author, workspace, key } = context;
    await author.goto(workspace);
    await saveVersion(author, version);
    const zip = bundle(market, key, version);
    const [response] = await Promise.all([
        author.waitForResponse(
            (r) => r.request().method() === 'POST' && new URL(r.url()).pathname.endsWith('/revisions'),
        ),
        upload(author, zip),
    ]);
    assert.ok([302, 303].includes(response.status()), '上传返回 ' + response.status());
    try {
        await until(
            () => {
                const state = sql(market, 'select state from plugin_revisions order by id desc limit 1');
                if (['invalid', 'interrupted'].includes(state)) throw Error('校验已结束');
                return state === 'ready';
            },
            '未校验通过',
            35000,
        );
    } catch {
        const result = sql(
            market,
            'select state,dispatch_generation,(select count(*) from jobs),(select count(*) from failed_jobs),validation_report from plugin_revisions order by id desc limit 1',
        );
        assert.fail('未校验通过，状态、代次、队列数、失败数与报告 ' + result);
    }
    await author.reload();
    await button(author, '提交审核').click();
    await until(
        () => sql(market, 'select state from plugin_revisions order by id desc limit 1') === 'submitted',
        '未送审',
    );
    return zip;
}

export async function openReview(reviewer, key) {
    const response = await reviewer.goto('/reviews');
    assert.equal(response.status(), 200);
    assertPrivate(response.headers());
    await reviewer
        .getByRole('link', { name: new RegExp(key) })
        .first()
        .click();
    await reviewer.waitForURL(/\/reviews\/\d+$/);
    await button(reviewer, '通过并发布').waitFor();
}

export async function revise(reviewer, context) {
    const { author, workspace, key } = context;
    await openReview(reviewer, key);
    await label(reviewer, '退回原因').fill('请补充配置步骤');
    await button(reviewer, '确认退回').click();
    await reviewer.waitForURL('**/reviews');
    await author.goto(workspace);
    await author.getByText('请补充配置步骤', { exact: true }).first().waitFor();
    await label(author, '更新说明').fill('新增配置说明');
    await button(author, '新建修订').click();
    await button(author, '提交审核').waitFor({ timeout: 20000 });
    await button(author, '提交审核').click();
    await author.getByText('待审核', { exact: true }).first().waitFor();
}

export async function publish(market, reviewer, zip) {
    await openReview(reviewer, zip.key);
    await capture(reviewer, 'review-detail');
    await button(reviewer, '通过并发布').click();
    await button(reviewer, '确认发布').click();
    await reviewer.waitForURL('**/reviews');
    const response = await fetch(market.origin + '/marketplace/catalog.json', { redirect: 'error' });
    assert.equal(response.status, 200);
    const catalog = await response.json();
    const match = catalog.plugins.filter((p) => p.id === zip.key);
    assert.equal(match.length, 1);
    assert.equal(match[0].version, zip.version);
    const downloads = match[0].downloads;
    assert.deepEqual(Object.keys(downloads), ['sqlite']);
    assert.equal(downloads.sqlite.sha256, zip.sha);
    assert.equal(downloads.sqlite.size, zip.bytes.length);
    return '/marketplace/' + downloads.sqlite.file;
}

export async function removePackage(operator, path, verb = '撤回') {
    const response = await operator.goto('/operations');
    assert.equal(response.status(), 200);
    assertPrivate(response.headers());
    await label(operator, verb + '路径').selectOption(path.replace(/^\/marketplace\//, ''));
    await button(operator, '预览' + verb).click();
    await label(operator, '操作原因').fill('本地验收' + verb);
    await capture(operator, 'operations-preview');
    await button(operator, '确认' + verb).click();
    await operator.waitForURL('**/operations');
    await operator
        .getByText('本地验收' + verb, { exact: true })
        .first()
        .waitFor();
}
