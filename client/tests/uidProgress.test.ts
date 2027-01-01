import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { accountKey, extraKeys, setProgressAccount } from '@/records/device';
import { syncFor } from '@/services/handbookSync';
import { migrate } from '@/flows/handbookMigration';

const fake = vi.hoisted(() => ({ exchange: vi.fn(), save: vi.fn(), load: vi.fn() }));
vi.mock('@/services/handbookSync', async original => ({
  ...await original<typeof import('@/services/handbookSync')>(), exchange: fake.exchange,
}));
vi.mock('@/records/marks/store', async () => ({
  ...await import('@/records/marks/oldMarksStore'),
  useMarksStore: { getState: () => fake },
}));
const a = 'CN:101', b = 'CN:202';
const [crop, flowers, ledger] = extraKeys;
const legacy = 'maapetit-crop-owned-v1';
const data = new Map<string, string>();
const storage = {
  getItem: (key: string) => data.get(key) ?? null,
  setItem: (key: string, value: string) => { data.set(key, value); },
} as Storage;
beforeEach(() => {
  data.clear();
  vi.resetAllMocks();
  vi.stubGlobal('localStorage', storage);
  vi.stubGlobal('window', new EventTarget());
});
afterEach(() => vi.unstubAllGlobals());

it('binds the crop, flower and ledger working copies to the page account', async () => {
  const { useCropNotes } = await import('@/records/cropNotes/cropNotesStore');
  const { useFlowerInventory } = await import('@/records/flowerInventory/flowerInventoryStore');
  setProgressAccount(a);
  useCropNotes.getState().setLevel(9);
  useFlowerInventory.getState().setCount('winter_adonis', 'cream', 5);
  useFlowerInventory.getState().setNote('winter_adonis', 'cream', 'picked', 2);
  for (const key of extraKeys) expect(data.has(accountKey(a, key))).toBe(true);
  setProgressAccount(b);
  expect(useCropNotes.getState().plantingLevel).toBe(6);
  expect(useFlowerInventory.getState().inventory).toEqual({});
  expect(useFlowerInventory.getState().ledger).toEqual({});
  useCropNotes.getState().setLevel(2);
  setProgressAccount(a);
  expect(useCropNotes.getState().plantingLevel).toBe(9);
  expect(useFlowerInventory.getState().inventory['winter_adonis:cream']).toBe(5);
  expect(useFlowerInventory.getState().ledger['winter_adonis:cream'].picked).toBe(2);
});

it('keeps a late reply and its baseline on the original UID and sends only the three extras', async () => {
  const wake = vi.fn();
  data.set(accountKey(a, flowers), '{"a:b":4}');
  data.set(accountKey(b, flowers), '{"a:b":9}');
  data.set(accountKey(a, legacy), '[9]');
  const send = vi.fn(async () => {
    setProgressAccount(b);
    return { revision: 1, values: { [flowers]: { 'a:b': 8 }, [legacy]: [1] } };
  });
  await syncFor(a, storage, send, wake)();
  expect(send).toHaveBeenCalledWith({ account: a, edits: { [flowers]: { before: null, after: { 'a:b': 4 } } } });
  expect(data.get(accountKey(b, flowers))).toBe('{"a:b":9}');
  expect(data.get('shared-base:' + accountKey(a, flowers))).toBe('{"a:b":8}');
  expect(data.get(accountKey(a, legacy))).toBe('[9]');
  expect(wake).toHaveBeenCalledWith(accountKey(a, flowers));
  expect(() => syncFor('default', storage)).toThrow();
});

it('defers without assigning, then backs up before claiming and commits only after upstream marks', async () => {
  data.set(legacy, '[1,2]');
  data.set(ledger, '{}');
  const select = vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce(b);
  fake.exchange.mockImplementation(async change => {
    if (change.migration === 'inspect') return { legacy: { pending: true, owner: null } };
    expect(change.account).toBe(b);
    expect(JSON.parse(data.get('maapetit:uid-migration-v2:backup')!)[legacy]).toBe('[1,2]');
    if (change.migration === 'claim') return { legacy: { owner: b, pending: true, marks: { [legacy]: [2,3] } } };
    if (change.migration === 'finish') expect(fake.save).toHaveBeenCalledTimes(1);
    else expect(change.edits).toEqual({ [ledger]: { before: null, after: {} } });
    return {};
  });
  await migrate([a,b], select);
  expect(fake.exchange).toHaveBeenCalledTimes(1);
  expect(data.size).toBe(2);
  await migrate([a,b], select);
  expect(fake.save).toHaveBeenCalledWith(b, { old: { crop: { things: ['1','2','3'], whole: false } } });
  expect(data.get('maapetit:uid-migration-v2')).toBe(b);
  expect(data.get(legacy)).toBe('[1,2]');
});

it('never claims when backup fails and auto-assigns the only UID once storage works', async () => {
  const select = vi.fn();
  data.set(crop, '{"plantingLevel":6,"pityCount":1}');
  fake.exchange.mockResolvedValue({ legacy: { pending: false, owner: null } });
  const write = vi.spyOn(storage, 'setItem').mockImplementationOnce(() => { throw new Error('quota'); });
  await expect(migrate([a], select)).rejects.toThrow('quota');
  expect(fake.exchange).toHaveBeenCalledTimes(1);
  write.mockRestore();
  await migrate([a], select);
  await migrate([a], select);
  expect(fake.exchange.mock.calls.filter(([q]) => q.account)).toHaveLength(1);
  expect(data.get('maapetit:uid-migration-v2')).toBe(a);
  expect(select).not.toHaveBeenCalled();
});

it('does not copy an already assigned mirror into a second account', async () => {
  data.set(legacy, '[1,2]');
  data.set('shared-base:' + legacy, '[1,2]');
  data.set(flowers, '{"rose:red":2}');
  data.set('shared-base:' + flowers, '{"rose:red":2}');
  data.set(crop, '{"plantingLevel":7,"pityCount":0}');
  fake.exchange.mockResolvedValue({ legacy: { pending: false, owner: a } });
  await migrate([a,b], async () => b);
  expect(fake.save).not.toHaveBeenCalled();
  expect(fake.exchange).toHaveBeenLastCalledWith({
    account: b, edits: { [crop]: { before: null, after: { plantingLevel: 7, pityCount: 0 } } },
  });
});

it('resumes the same migration after a failed marks write, without an early finish', async () => {
  fake.exchange.mockResolvedValue({ legacy: { owner: b, pending: true, marks: { [legacy]: [1] } } });
  fake.save.mockRejectedValueOnce(new Error('offline'));
  const choose = vi.fn();
  await expect(migrate([a,b], choose)).rejects.toThrow('offline');
  expect(data.has('maapetit:uid-migration-v2')).toBe(false);
  expect(fake.exchange.mock.calls.some(([q]) => q.migration === 'finish')).toBe(false);
  await migrate([a,b], choose);
  expect(choose).not.toHaveBeenCalled();
  expect(data.get('maapetit:uid-migration-v2')).toBe(b);
  expect(fake.exchange).toHaveBeenLastCalledWith({ account: b, migration: 'finish', edits: {} });
});
