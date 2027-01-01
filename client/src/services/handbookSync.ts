import { toast } from 'sonner';
import { isTauri } from '@/utils/paths';
import { tellSaved } from '@/records/device';

// Keep existing readers and offline edits working. Only these progress fields leave the browser.
const keys = [
  'crop-owned', 'crop-meta', 'flower-owned', 'flower-inventory', 'flower-ledger',
  'creature-owned', 'neighbor-met', 'furniture-owned', 'clothing-owned',
  'starsea-visited', 'starsea-chest',
].map(name => `maapetit-${name}-v1`);
type Edit = { before: unknown; after: unknown };
type Snapshot = { revision: number; values: Record<string, unknown> };
type Exchange = (change: { revision?: number; edits: Record<string, Edit> }) => Promise<Snapshot | null>;

const exchange: Exchange = async change => {
  if (isTauri()) {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke('sync_handbook', { change });
  }
  const response = await fetch('/api/handbook/sync', {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(change), cache: 'no-store', signal: AbortSignal.timeout(10000),
  });
  if (!response.ok) throw new Error(String(response.status));
  return response.json();
};

export function createHandbookSync(storage: Storage, send: Exchange, reload: (key: string) => void, syncKeys = keys) {
  let revision: number | undefined;
  return async () => {
    const edits: Record<string, Edit> = {};
    const captured = new Map<string, string | null>();
    for (const key of syncKeys) {
      const raw = storage.getItem(key);
      const base = storage.getItem('shared-base:' + key);
      captured.set(key, raw);
      if (!raw) {
        if (base) revision = undefined;
        continue;
      }
      if (raw === base) continue;
      if (!base && storage.getItem('pre-sync:' + key) === null) {
        storage.setItem('pre-sync:' + key, raw);
      }
      let after: unknown;
      try { after = JSON.parse(raw); } catch { continue; }
      if (!after || typeof after !== 'object') continue;
      if (!base && key === 'maapetit-crop-meta-v1') {
        const meta = after as { plantingLevel?: number; pityCount?: number };
        after = {
          plantingLevel: Math.max(1, Math.min(12, Math.trunc(Number(meta.plantingLevel) || 6))),
          pityCount: Math.max(0, Math.min(4, Math.trunc(Number(meta.pityCount) || 0))),
        };
      }
      edits[key] = { before: base ? JSON.parse(base) : null, after };
    }
    const result = await send({ revision, edits });
    if (!result) return;
    for (const key of syncKeys) {
      if (!Object.prototype.hasOwnProperty.call(result.values, key)) continue;
      const raw = captured.get(key);
      const current = storage.getItem(key);
      const baseKey = 'shared-base:' + key;
      // Preserve edits made while a previous write was being acknowledged.
      if (current !== raw) {
        if (edits[key] && raw) storage.setItem(baseKey, raw);
        continue;
      }
      const next = JSON.stringify(result.values[key]);
      if (next !== current) storage.setItem(key, next);
      storage.setItem(baseKey, next);
      if (next !== current) reload(key);
    }
    revision = result.revision;
  };
}

export function startHandbookSync() {
  let stopped = false;
  let busy = false;
  let again = false;
  let warned = false;
  let sync: ReturnType<typeof createHandbookSync> | undefined;
  async function run() {
    if (stopped) return;
    if (busy) { again = true; return; }
    busy = true;
    try {
      sync ??= createHandbookSync(localStorage, exchange, tellSaved,
        // Account marks now use the host's per-account records. Never replay pre-migration lists.
        ['maapetit-crop-meta-v1', 'maapetit-flower-inventory-v1', 'maapetit-flower-ledger-v1']);
      await sync();
      if (warned) toast.dismiss('handbook-offline');
      warned = false;
    } catch {
      if (!warned && !stopped) {
        toast.warning('图鉴暂未同步到主机，将自动重试。', { id: 'handbook-offline' });
        warned = true;
      }
    } finally {
      busy = false;
      if (again) { again = false; void run(); }
    }
  }
  const wake = () => { void run(); };
  const timer = window.setInterval(() => { if (!document.hidden) wake(); }, 3000);
  window.addEventListener('maapetit-device-record-saved', wake);
  window.addEventListener('online', wake);
  document.addEventListener('visibilitychange', wake);
  wake();
  return () => {
    stopped = true;
    window.clearInterval(timer);
    window.removeEventListener('maapetit-device-record-saved', wake);
    window.removeEventListener('online', wake);
    document.removeEventListener('visibilitychange', wake);
  };
}
