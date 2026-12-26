import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium } from 'playwright-core';
import { run, secret, withMarket } from './market.mjs';

export function sql(market, query) {
    const db = new URL(market.service.DATABASE_URL);
    assert.match(db.pathname, /^\/pear_market_test_[\da-f]{32}$/);
    const env = {
        ...market.env,
        PGHOST: db.hostname,
        PGPORT: db.port || '5432',
        PGUSER: decodeURIComponent(db.username),
        PGPASSWORD: decodeURIComponent(db.password),
        PGDATABASE: db.pathname.slice(1),
    };
    return run('psql', ['-X', '-qAtw', '-v', 'ON_ERROR_STOP=1'], { env, input: query }).toString().trim();
}

export async function until(read, description, timeout = 20000) {
    const stop = Date.now() + timeout;
    do {
        const value = await read();
        if (value) return value;
        await delay(120);
    } while (Date.now() < stop);
    assert.fail(description);
}

async function worker(market, mails) {
    const child = spawn(market.binary, ['queue:work', 'database', '--sleep=1', '--max-time=480'], {
        cwd: market.cwd,
        env: market.service,
        stdio: ['ignore', 'pipe', 'pipe'],
    });
    for (const input of [child.stdout, child.stderr]) {
        createInterface({ input }).on('line', (line) => {
            const match = line.match(/https?:\/\/(?:127\.0\.0\.1|localhost):\d+\/verify-email\/[\w/-]+\?[\w%=&.+~-]+/);
            if (match && new URL(match[0]).origin === market.origin) mails.push(match[0]);
        });
    }
    await once(child, 'spawn');
    return async () => {
        if (child.exitCode !== null || child.signalCode) assert.fail('队列 worker 提前退出');
        const close = once(child, 'close');
        child.kill();
        const force = setTimeout(() => child.kill('SIGKILL'), 4000);
        try {
            await close;
        } finally {
            clearTimeout(force);
        }
    };
}

export function withPortal(check, options = {}) {
    return withMarket(
        'sqlite',
        async (market) => {
            const browser = await chromium.launch();
            const mails = [];
            let stop = await worker(market, mails);
            const stopWorker = async () => {
                await stop?.();
                stop = undefined;
            };
            const startWorker = async () => {
                assert.ok(!stop);
                stop = await worker(market, mails);
            };
            try {
                const pageFor = async (width = 1440) => {
                    const page = await browser.newPage({
                        locale: 'zh-CN',
                        baseURL: market.origin,
                        viewport: { width, height: 850 },
                    });
                    page.setDefaultTimeout(10000);
                    return page;
                };
                return await check({ ...market, browser, mails, pageFor, startWorker, stopWorker });
            } finally {
                await browser.close();
                await stopWorker();
            }
        },
        {
            MAIL_MAILER: 'log',
            LOG_CHANNEL: 'stderr',
            LOG_LEVEL: 'info',
            SESSION_DRIVER: 'database',
            SESSION_ENCRYPT: 'true',
            CACHE_STORE: 'database',
            BCRYPT_ROUNDS: '4',
            QUEUE_CONNECTION: 'database',
            ...options,
        },
    );
}

export const label = (page, name) => page.getByLabel(name, { exact: true });
export const button = (page, name) => page.getByRole('button', { name, exact: true });

export async function register(market, page, name = '测试作者') {
    const email = 'pear-' + secret() + '@example.test';
    const password = secret() + 'aA1!';
    const response = await page.goto('/register');
    assert.equal(response.status(), 200);
    assertPrivate(response.headers());
    await label(page, '姓名').fill(name);
    await label(page, '邮箱').fill(email);
    await label(page, '密码').fill(password);
    await label(page, '确认密码').fill(password);
    await button(page, '注册').click();
    await page.waitForURL('**/verify-email');
    await button(page, '重发邮件').waitFor();
    const link = await until(() => market.mails.shift(), '未收到测试 worker 的邮箱验证通知');
    try {
        await page.goto(link);
        await page.waitForURL(/\/developer(?:\/plugins)?$/);
    } catch {
        assert.fail('测试邮件验证后未进入工作区');
    }
    await button(page, '新建插件').waitFor();
    const id = Number(
        sql(market, "select id from users where email='" + email + "' and email_verified_at is not null"),
    );
    assert.ok(id > 0);
    return { email, password, id };
}

export function assertPrivate(headers) {
    assert.match(headers['cache-control'] || '', /no-store/);
    assert.match(headers['content-security-policy'] || '', /frame-ancestors 'none'/);
    assert.equal(headers['x-frame-options'], 'DENY');
}

export async function createPlugin(page, key = 'orchard') {
    await button(page, '新建插件').click();
    await label(page, '插件 ID').fill(key);
    await label(page, '插件名称').fill(key);
    await label(page, '插件介绍').fill(key + ' 示例页面');
    await label(page, '默认启用').check();
    await button(page, '保存草稿').click();
    await page.waitForURL(/\/developer\/plugins\/\d+$/);
    return new URL(page.url()).pathname;
}

export async function saveVersion(page, version = '0.1.0') {
    await button(page, '新建版本').click();
    await label(page, '版本号').fill(version);
    await label(page, '更新说明').fill('更新 ' + version);
    assert.equal(await label(page, '版本号').inputValue(), version);
    assert.equal(await label(page, '更新说明').inputValue(), '更新 ' + version);
    await button(page, '保存版本').click();
    await label(page, 'SQLite 插件包').waitFor({ state: 'attached' });
}

export async function upload(page, bundle, driver = 'SQLite') {
    await label(page, driver + ' 插件包').setInputFiles(bundle.path);
    await label(page, driver + ' 适配说明').fill('已核对 ' + driver + ' 数据库');
    await button(page, '上传并校验').click();
}
