import { useRef, useState } from 'react';
import type { Package } from '@/marketplace/catalog';
import { Icon } from './Icons';

type CommandProps = { text: string; label: string };

export function CopyCommand({ text, label }: CommandProps) {
    const code = useRef<HTMLElement>(null);
    const [message, setMessage] = useState('');
    async function copy() {
        try {
            await navigator.clipboard.writeText(text);
            setMessage('已复制');
        } catch {
            if (code.current) {
                const range = document.createRange();
                range.selectNodeContents(code.current);
                const selection = window.getSelection();
                selection?.removeAllRanges();
                selection?.addRange(range);
            }
            setMessage('请手动复制');
        }
    }
    return (
        <div className="command">
            <code ref={code}>{text}</code>
            <button onClick={copy}>
                <Icon name="copy" />
                {label}
            </button>
            <span role="status">{message}</span>
        </div>
    );
}

export function Installation({ item }: { item: Package }) {
    const file = '"$HOME/Downloads/' + item.file.split('/').at(-1) + '"';
    return (
        <section className="installation" key={item.file}>
            <h2>安装步骤</h2>
            <p>
                先备份项目和数据库，检查 ZIP 中的源码。以下命令从项目根目录运行，假设 ZIP 保存在用户的 Downloads
                文件夹。
            </p>
            <ol>
                <li>
                    核对输出与下载区的 SHA-256。两者不一致时请停止安装。
                    <CopyCommand label="复制校验命令" text={'shasum -a 256 ' + file} />
                </li>
                <li>
                    校验通过后，安装并启用插件。
                    <CopyCommand
                        label="复制安装命令"
                        text={'pear-admin-laravel plugin install --path ' + file + ' --enable'}
                    />
                </li>
                <li>
                    启动或重启项目。
                    <CopyCommand label="复制启动命令" text="pear-admin-laravel start" />
                </li>
            </ol>
        </section>
    );
}
