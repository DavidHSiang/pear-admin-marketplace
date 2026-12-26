import { execFileSync } from 'node:child_process';
import { X509Certificate, createHash } from 'node:crypto';
import { readFile, writeFile, mkdtemp } from 'node:fs/promises';
import { join } from 'node:path';

export async function certificate(dir) {
    const cwd = await mkdtemp(join(dir, 'candidate-'));
    const openssl = (...args) => execFileSync('openssl', args, { cwd, stdio: 'pipe' });
    const caPath = join(cwd, 'ca.pem');
    await writeFile(
        join(cwd, 'ext.cnf'),
        [
            '[req]',
            'distinguished_name=dn',
            '[dn]',
            '[issuer]',
            'basicConstraints=critical,CA:TRUE',
            'keyUsage=critical,keyCertSign,cRLSign',
            'subjectKeyIdentifier=hash',
            '[server]',
            'basicConstraints=critical,CA:FALSE',
            'subjectAltName=IP:127.0.0.1,DNS:localhost,IP:::1',
            'extendedKeyUsage=serverAuth',
            'keyUsage=critical,digitalSignature,keyEncipherment',
            'authorityKeyIdentifier=keyid,issuer',
            '',
        ].join('\n'),
    );
    const req = ['req', '-new', '-newkey', 'rsa:2048', '-nodes', '-sha256', '-config', 'ext.cnf'];
    openssl(
        ...req,
        '-x509',
        '-extensions',
        'issuer',
        '-days',
        '1',
        '-subj',
        '/CN=Temporary Marketplace Test',
        '-keyout',
        'ca.key',
        '-out',
        'ca.pem',
    );
    openssl(...req, '-subj', '/CN=localhost', '-keyout', 'server.key', '-out', 'server.csr');
    openssl(
        'x509',
        '-req',
        '-in',
        'server.csr',
        '-CA',
        'ca.pem',
        '-CAkey',
        'ca.key',
        '-CAcreateserial',
        '-out',
        'server.pem',
        '-days',
        '1',
        '-sha256',
        '-extfile',
        'ext.cnf',
        '-extensions',
        'server',
    );
    const [key, cert, ca] = await Promise.all(
        ['server.key', 'server.pem', 'ca.pem'].map((f) => readFile(join(cwd, f))),
    );
    const spki = createHash('sha256')
        .update(new X509Certificate(cert).publicKey.export({ type: 'spki', format: 'der' }))
        .digest('base64');
    return { key, cert, ca, spki, caPath };
}
