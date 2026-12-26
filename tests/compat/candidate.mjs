import { createServer } from 'node:http';
import { request } from 'node:http';
import { certificate } from './tls.mjs';
import { createServer as secureServer, get } from 'node:https';
import { listen } from './market.mjs';

export async function headersFor(url, ca) {
    return await new Promise((resolve, reject) => {
        get(url, { ca }, (response) => {
            response.resume();
            const headers = [];
            for (let i = 0; i < response.rawHeaders.length; i += 2)
                headers.push({ name: response.rawHeaders[i], value: response.rawHeaders[i + 1] });
            resolve(headers);
        }).on('error', reject);
    });
}

// v2.2.0 uses bundled public roots. Only expose this candidate's verified assets to the legacy CLI.
export async function bridge(origin, ca, run) {
    const bridgeServer = createServer((req, res) => {
        if (
            req.method !== 'GET' ||
            !/^\/marketplace\/(?:catalog\.json|packages\/[a-zA-Z0-9._/-]+\.zip)$/.test(req.url) ||
            req.url.includes('..')
        )
            return res.writeHead(404).end();
        get(origin + req.url, { ca }, (r) => {
            if (r.statusCode !== 200) {
                r.resume();
                res.writeHead(502).end();
                return;
            }
            res.writeHead(200, {
                'content-type': r.headers['content-type'],
                'content-length': r.headers['content-length'],
                'cache-control': 'no-store',
            });
            r.pipe(res);
        }).on('error', () => res.writeHead(502).end());
    });
    try {
        const port = await listen(bridgeServer);
        return await run('http://127.0.0.1:' + port);
    } finally {
        if (bridgeServer.listening) await bridgeServer[Symbol.asyncDispose]();
    }
}

export async function candidate(market, check) {
    const tls = await certificate(market.cwd);
    const paths = [];
    const server = secureServer(tls, (req, res) => {
        if (
            req.headers.host !== '127.0.0.1:' + server.address().port ||
            !['GET', 'HEAD'].includes(req.method) ||
            !/^\/(?!\/)/.test(req.url)
        )
            return res.writeHead(400).end();
        paths.push(req.url);
        const upstream = request(
            market.origin,
            {
                path: server.rewrite && req.url.endsWith('.zip') ? '/marketplace/catalog.json' : req.url,
                method: req.method,
                headers: { host: req.headers.host, accept: req.headers.accept || '*/*' },
            },
            (r) => {
                if (server.badHeaders) r.headers['cache-control'] = 'public';
                res.writeHead(r.statusCode, r.headers);
                r.pipe(res);
            },
        );
        upstream.on('error', () => res.writeHead(502).end());
        upstream.end();
    });
    try {
        const origin = 'https://127.0.0.1:' + (await listen(server));
        return await check({ origin, server, paths, ...tls });
    } finally {
        if (server.listening) await server[Symbol.asyncDispose]();
    }
}
