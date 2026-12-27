export const accessLabels = { free: '公开免费', private: '私有', paid: '官方付费' } as const;
export type PluginAccess = { access: keyof typeof accessLabels; price_cents: number };

const yuan = new Intl.NumberFormat('zh-CN', { style: 'currency', currency: 'CNY' });

export function price(cents: number) {
    return yuan.format(cents / 100);
}

export function accessLabel({ access, price_cents }: PluginAccess) {
    return access === 'paid' ? accessLabels.paid + ' · ' + price(price_cents) : accessLabels[access];
}
