import assert from 'node:assert/strict';
import { existsSync, readdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { test } from 'node:test';
import { catalogPath, drivers, host, init, listen, sha256, verifyProject, withMarket } from './market.mjs';

for (const driver of drivers) {
    test('market-' + driver, (t) => withMarket(driver, (market) => verifyProject(t, market)));
}

for (const [fault, driver, message] of [
    ['missing-driver', 'mysql', '插件 dict 暂不支持 mysql'],
    ['corrupt', 'sqlite', '插件 dict 的 SHA-256 校验失败'],
]) {
    test('market-' + fault, (t) =>
        withMarket(driver, async (market) => {
            const result = await faultyInit(t, market, fault);
            assert.equal(result.code, 1, fault + ' 必须阻止创建项目');
            assert.ok(result.output.includes(message), '未报告指定的插件错误');
            assert.ok(!existsSync(market.target), '失败后保留了目标目录');
            assert.ok(!readdirSync(market.cwd).some((name) => name.startsWith('.pear-init-')), '未清理生成暂存目录');
            t.diagnostic(message + '，目标目录和暂存目录均不存在');
            await verifyProject(t, market);
        }),
    );
}

async function faultyInit(t, market, fault) {
    const expected = fault === 'missing-driver' ? market.expected.requests.slice(0, 1) : market.expected.requests;
    const sent = [];
    let proxyError;
    const proxy = createServer(async (request, response) => {
        try {
            const entry = expected[sent.length];
            assert.ok(entry && request.method === 'GET' && request.url === entry.path, '向导请求了意外地址');
            assert.ok(!request.headers.authorization && !request.headers.cookie, '向导请求附带了身份凭据');
            const upstream = await fetch(market.origin + entry.path, {
                redirect: 'error',
                signal: AbortSignal.timeout(5000),
            });
            assert.equal(upstream.status, 200);
            let bytes = Buffer.from(await upstream.arrayBuffer());
            assert.equal(bytes.length, entry.bytes);
            assert.equal(sha256(bytes), entry.sha256);
            if (fault === 'missing-driver') {
                const catalog = JSON.parse(bytes);
                const dict = catalog.plugins.find((item) => item.id === 'dict');
                delete dict.downloads[market.driver];
                assert.deepEqual(Object.keys(dict.downloads).sort(), drivers.filter((d) => d !== market.driver).sort());
                bytes = Buffer.from(JSON.stringify(catalog));
            } else if (entry.path !== catalogPath) {
                bytes[0] ^= 1;
            }
            sent.push({ path: entry.path, status: 200, bytes: bytes.length, sha256: sha256(bytes) });
            response.writeHead(200, {
                'content-type': upstream.headers.get('content-type'),
                'content-length': bytes.length,
            });
            response.end(bytes);
        } catch (error) {
            proxyError = error;
            response.writeHead(502).end();
        }
    });
    const port = await listen(proxy);
    try {
        const result = await init({ ...market, origin: 'http://' + host + ':' + port });
        if (proxyError) throw proxyError;
        assert.deepEqual(result.requests, expected);
        assert.equal(sent.length, expected.length);
        assert.notEqual(sent.at(-1).sha256, expected.at(-1).sha256, '未注入故障');
        t.diagnostic('上游 GET ' + JSON.stringify(result.requests));
        t.diagnostic('故障响应 ' + JSON.stringify(sent.at(-1)));
        return result;
    } finally {
        await proxy[Symbol.asyncDispose]();
    }
}
