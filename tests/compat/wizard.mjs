import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { cli, secret } from './market.mjs';

export async function wizard(
    market,
    browser,
    {
        name = 'market-admin',
        plugin = 'dict',
        origin = market.origin,
        driver = 'sqlite',
        executable = cli,
        clientEnv = {},
        flags = ['--marketplace-url', origin + '/marketplace/index.html'],
        beforeSelect,
    } = {},
) {
    const { cwd } = market;
    const page = await browser.newPage({ viewport: { width: 1260, height: 820 } });
    page.setDefaultTimeout(15000);
    const child = spawn(executable, ['init', '--no-open', ...flags], {
        cwd,
        env: {
            ...market.env,
            CARGO_HOME: cwd,
            CARGO_NET_OFFLINE: process.env.CARGO_NET_OFFLINE,
            RUSTUP_HOME: process.env.RUSTUP_HOME ?? join(homedir(), '.rustup'),
            ...clientEnv,
        },
        stdio: ['ignore', 'pipe', 'ignore'],
        timeout: 230000,
    });
    const exited = once(child, 'exit');
    const lines = createInterface({ input: child.stdout });
    async function close() {
        if (child.exitCode === null && child.signalCode === null && child.kill()) await exited;
        lines.close();
        await page.close();
    }
    try {
        const url = await new Promise((resolve, reject) => {
            const timer = setTimeout(() => reject(Error('未收到向导地址')), 25000);
            const fail = () => {
                clearTimeout(timer);
                reject(Error('向导启动失败'));
            };
            lines.once('close', fail);
            lines.on('line', (text) => {
                if (/^http:\/\/127\.0\.0\.1:\d+\/[\w-]+\/$/.test(text)) {
                    clearTimeout(timer);
                    lines.off('close', fail);
                    resolve(text);
                }
            });
        });
        await page.goto(url);
        await page.locator('#name').fill(name);
        await page.locator('#driver').selectOption(driver);
        if (driver === 'mysql') await page.locator('#password').fill(secret());
        await page.locator('#submit').click();
        const password = secret() + 'Az';
        await page.locator('#adminUsername').fill('market-owner');
        await page.locator('#adminPassword').fill(password);
        await page.locator('#adminConfirmPassword').fill(password);
        await page.locator('#submit').click();
        if (beforeSelect) await beforeSelect(page);
        await page.locator('#marketSearch').fill(plugin);
        const choice = page.locator('#plugin-' + plugin);
        await choice.check();
        async function submit(failure = false) {
            await page.locator('#submit').click();
            if (failure) {
                await page.locator('#error').waitFor();
                assert.ok((await page.locator('#error').innerText()).trim());
                assert.ok(await choice.isChecked());
                assert.equal(existsSync(join(cwd, name)), false);
            } else {
                await page.getByText('项目已创建').waitFor({ timeout: 120000 });
                assert.equal((await exited)[0], 0);
                assert.ok(existsSync(join(cwd, name, 'plugins', plugin, 'plugin.toml')));
            }
        }
        return { page, child, submit, close };
    } catch (error) {
        await close();
        throw error;
    }
}
