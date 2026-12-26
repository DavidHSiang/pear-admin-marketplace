import '../../css/app.css';
import { createRoot } from 'react-dom/client';
import Index from '@/pages/Marketplace/Index';
import { isDriver } from './catalog';

const root = document.getElementById('app');
if (!root) throw new Error('缺少插件市场入口。');

const params = new URLSearchParams(location.search);
const embeds = params.getAll('embed');
const drivers = params.getAll('db');
const locked =
    embeds.length === 1 && embeds[0] === '1' && drivers.length === 1 && isDriver(drivers[0]) ? drivers[0] : null;
const mode = embeds.length === 0 ? 'standalone' : locked ? 'locked' : 'invalid';

createRoot(root).render(<Index catalogUrl="/marketplace/catalog.json" embedMode={mode} lockedDriver={locked} />);
