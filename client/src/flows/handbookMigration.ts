import { create } from 'zustand';
import { toast } from 'sonner';
import { followShown } from '@/records/account/store';
import { legacyDevice, accountKey, extraKeys, named, progressOwner } from '@/records/device';
import { useMarksStore, LISTS, alreadySettled, oldLists, settle, type OldList } from '@/records/marks/store';
import { exchange, syncFor, type Legacy } from '@/services/handbookSync';

type Choice = { accounts: string[]; choose: (account: string | null) => void };
export const useMigration = create<{ choice: Choice | null }>(() => ({ choice: null }));
export function combineLists(host: Legacy['marks'], local: ReturnType<typeof oldLists>, single: boolean) {
  const old: Record<string, OldList> = {};
  for (const [name, { list }] of Object.entries(LISTS)) {
    const ids = host?.[list];
    const here = local?.[name];
    if (!Array.isArray(ids) && !here) continue;
    const things = new Set(here?.things ?? []);
    if (Array.isArray(ids)) for (const id of ids) {
      const item = String(id);
      if (!/^[^\p{Cc}]{1,64}$/u.test(item)) throw new Error('Invalid legacy mark');
      things.add(item);
    }
    old[name] = { things: [...things], whole: single && !!here?.whole };
  }
  return old;
}

export async function migrate(accounts: string[], select: (list: string[]) => Promise<string | null>) {
  const status = (await exchange({ migration: 'inspect', edits: {} }))?.legacy;
  if (!status) throw new Error('Incompatible host');
  const localDone = legacyDevice.done();
  // Once a host profile has an owner, another device must not assign its
  // unchanged mirror to a different UID together with local-only notes.
  const needed = (key: string) => !status.owner || status.pending || !legacyDevice.mirrored(key);
  const previous = localDone || alreadySettled() ? null : oldLists();
  const entries = Object.entries(previous ?? {}).filter(([name]) => needed(LISTS[name].list));
  const lists = entries.length ? Object.fromEntries(entries) : null;
  const extras = localDone ? [] : extraKeys.filter(key => needed(key) && legacyDevice.raw(key));
  if (!status.pending && !lists && !extras.length) return true;
  if (!accounts.length) return false;
  const prior = legacyDevice.owner();
  const assigned = status.pending ? status.owner : null;
  const owner = assigned ?? prior ?? (accounts.length === 1 ? accounts[0] : await select(accounts));
  if (!owner) return true; // Later: no changes, ask again next launch.
  if (!accounts.includes(owner)) throw new Error('Unknown migration account');
  if (!localDone) legacyDevice.backup(Object.values(LISTS).map(item => item.list));
  const claim = status.pending ? (await exchange({ account: owner, migration: 'claim', edits: {} }))?.legacy : status;
  if (!claim || (status.pending && claim.owner !== owner)) throw new Error('Claim failed');
  if (!localDone) legacyDevice.assign(owner);
  const old = combineLists(claim.marks, lists, accounts.length === 1);
  if (Object.keys(old).length) await useMarksStore.getState().save(owner, { old });
  if (extras.length) {
    const edits = Object.fromEntries(extras.map(key => {
      const raw = legacyDevice.raw(key);
      return [key, { before: null, after: JSON.parse(raw!) }];
    }));
    await exchange({ account: owner, edits });
  }
  if (claim.pending) await exchange({ account: owner, migration: 'finish', edits: {} });
  if (!localDone) {
    if (lists && !settle()) throw new Error('Local receipt failed');
    legacyDevice.finish(owner);
  }
  await useMarksStore.getState().load();
  toast.success('旧图鉴数据已备份并迁移至 ' + owner);
  return true;
}

export function startHandbookSync() {
  let stopped = false, busy = false, again = false, warned = false, migrated = false;
  const sessions = new Map<string, () => Promise<void>>();
  const dirty = new Set<string>();
  let cancel: (() => void) | undefined;
  const select = (accounts: string[]) => new Promise<string | null>(resolve => {
    if (stopped) return resolve(null);
    const choose = (key: string | null) => {
      cancel = undefined;
      useMigration.setState({ choice: null });
      resolve(key);
    };
    cancel = () => choose(null);
    useMigration.setState({ choice: { accounts, choose } });
  });
  async function run() {
    if (stopped) return;
    if (busy) { again = true; return; }
    busy = true;
    try {
      if (!useMarksStore.getState().record) await useMarksStore.getState().load();
      if (stopped) return;
      const current = progressOwner();
      if (current) dirty.add(current);
      const record = useMarksStore.getState().record;
      // Keep account-specific edits flowing even when a legacy file is damaged.
      let migrationFailure: unknown;
      if (!migrated && record) {
        const accounts = record.accounts.filter(a => a.uid && named(a.key)).map(a => a.key);
        if (accounts.length) {
          try { migrated = await migrate(accounts, select); }
          catch (error) { migrationFailure = error; }
        }
      }
      for (const key of [...dirty]) {
        if (stopped) return;
        const sync = sessions.get(key) ?? syncFor(key);
        sessions.set(key, sync);
        dirty.delete(key);
        try { await sync(); } catch (e) { dirty.add(key); throw e; }
      }
      if (migrationFailure) throw migrationFailure;
      if (warned) toast.dismiss('handbook-offline');
      warned = false;
    } catch {
      if (!warned && !stopped) {
        toast.warning('图鉴同步或迁移未完成，已保留原数据，将自动重试。', { id: 'handbook-offline' });
        warned = true;
      }
    } finally {
      busy = false;
      if (again) { again = false; void run(); }
    }
  }
  const wake = () => { void run(); };
  const changed = (event: Event) => {
    const key = (event as CustomEvent<string>).detail;
    const owner = progressOwner();
    if (!owner || !extraKeys.some(k => key === accountKey(owner, k))) return;
    dirty.add(owner);
    wake();
  };
  const leave = followShown(wake);
  const timer = window.setInterval(() => { if (!document.hidden) wake(); }, 3000);
  window.addEventListener('maapetit-device-record-saved', changed);
  window.addEventListener('online', wake);
  document.addEventListener('visibilitychange', wake);
  return () => {
    stopped = true;
    cancel?.();
    leave();
    window.clearInterval(timer);
    window.removeEventListener('maapetit-device-record-saved', changed);
    window.removeEventListener('online', wake);
    document.removeEventListener('visibilitychange', wake);
  };
}
