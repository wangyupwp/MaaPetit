import { expect, it, vi } from 'vitest';
import { createHandbookSync } from '@/services/handbookSync';

const key = 'maapetit-crop-owned-v1';
function store() {
  const values = new Map<string, string>();
  return {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => { values.set(k, v); },
  } as Storage;
}

it('backs up legacy data once and imports only handbook keys', async () => {
  const local = store();
  local.setItem(key, '[1]');
  local.setItem('other', 'private');
  const send = vi.fn(async () => ({ revision: 1, values: { [key]: [1, 2] } }));
  const reload = vi.fn();
  const sync = createHandbookSync(local, send, reload);
  await sync();
  expect(send).toHaveBeenCalledWith({ edits: { [key]: { before: null, after: [1] } } });
  expect(local.getItem('pre-sync:' + key)).toBe('[1]');
  expect(local.getItem(key)).toBe('[1,2]');
  expect(reload).toHaveBeenCalledWith(key);
  await sync();
  expect(send).toHaveBeenLastCalledWith({ revision: 1, edits: {} });
});

it('retains changes during an in-flight request and retries after disconnection', async () => {
  const local = store();
  local.setItem(key, '[1]');
  const send = vi.fn()
    .mockRejectedValueOnce(new Error('offline'))
    .mockImplementationOnce(async () => {
      local.setItem(key, '[2]');
      return { revision: 1, values: { [key]: [1, 3] } };
    })
    .mockResolvedValueOnce({ revision: 2, values: { [key]: [2, 3] } });
  const sync = createHandbookSync(local, send, vi.fn());
  await expect(sync()).rejects.toThrow('offline');
  await sync();
  expect(local.getItem(key)).toBe('[2]');
  await sync();
  expect(send).toHaveBeenLastCalledWith({ revision: 1, edits: { [key]: { before: [1], after: [2] } } });
  expect(local.getItem(key)).toBe('[2,3]');
  expect(local.getItem('pre-sync:' + key)).toBe('[1]');
});
