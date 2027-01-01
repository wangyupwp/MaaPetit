import { isTauri } from '@/utils/paths';
import { accountKey, extraKeys, named, tellSaved } from '@/records/device';

// Keep existing readers and offline edits working. Only these progress fields leave the browser.
const keys = [
  'crop-owned', 'crop-meta', 'flower-owned', 'flower-inventory', 'flower-ledger',
  'creature-owned', 'neighbor-met', 'furniture-owned', 'clothing-owned',
  'starsea-visited', 'starsea-chest',
].map(name => `maapetit-${name}-v1`);
type Edit = { before: unknown; after: unknown };
export type Legacy = { owner: string | null; pending: boolean; marks?: Record<string, unknown> };
type Snapshot = { legacy?: Legacy; revision: number; values: Record<string, unknown> };
type Exchange = (change: { account?: string; migration?: 'inspect' | 'claim' | 'finish'; revision?: number; edits: Record<string, Edit> }) => Promise<Snapshot | null>;

export const exchange: Exchange = async change => {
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

export function createHandbookSync(storage: Storage, send: Exchange, reload: (key: string) => void, syncKeys = keys, account?: string) {
  let revision: number | undefined;
  return async () => {
    const edits: Record<string, Edit> = {};
    const captured = new Map<string, string | null>();
    for (const key of syncKeys) {
      const local = account ? accountKey(account, key) : key;
      const raw = storage.getItem(local);
      const base = storage.getItem('shared-base:' + local);
      captured.set(key, raw);
      if (!raw) {
        if (base) revision = undefined;
        continue;
      }
      if (raw === base) continue;
      if (!base && storage.getItem('pre-sync:' + local) === null) {
        storage.setItem('pre-sync:' + local, raw);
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
    const result = await send({ account, revision, edits });
    if (!result) return;
    for (const key of syncKeys) {
      if (!Object.prototype.hasOwnProperty.call(result.values, key)) continue;
      const raw = captured.get(key);
      const local = account ? accountKey(account, key) : key;
      const current = storage.getItem(local);
      const baseKey = 'shared-base:' + local;
      // Preserve edits made while a previous write was being acknowledged.
      if (current !== raw) {
        if (edits[key] && raw) storage.setItem(baseKey, raw);
        continue;
      }
      const next = JSON.stringify(result.values[key]);
      if (next !== current) storage.setItem(local, next);
      storage.setItem(baseKey, next);
      if (next !== current) reload(local);
    }
    revision = result.revision;
  };
}


export function syncFor(account: string, storage: Storage = localStorage, send: Exchange = exchange, reload = tellSaved) {
  if (!named(account)) throw new Error('Missing UID');
  return createHandbookSync(storage, send, reload, extraKeys, account);
}
