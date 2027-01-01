import { savedText, saveText, createDeviceRecord, type DeviceRecord, type Format } from './deviceRecord';

export const extraKeys = ['maapetit-crop-meta-v1', 'maapetit-flower-inventory-v1', 'maapetit-flower-ledger-v1'];
export const accountKey = (uid: string, key: string) => 'uid-v2:' + uid + ':' + key;
export const named = (key: string | null): key is string => !!key && /^CN:[0-9]{1,32}$/.test(key);
const listeners = new Set<() => void>();
let enabled = false;
let shown: string | null = null;
export function setProgressAccount(key: string | null) {
  if (enabled && shown === key) return;
  enabled = true;
  shown = key;
  for (const change of listeners) change();
}

export function progressOwner() {
  return named(shown) ? shown : null;
}

// Keep old files readable before the application starts. Once started, never
// write a UID's edits into an unscoped key, even during an account transition.
export function createProgressRecord<T>(key: string, format: Format<T>): DeviceRecord<T> {
  const current = () => createDeviceRecord(enabled ? accountKey(progressOwner() ?? 'unassigned', key) : key, format);
  return {
    get key() { return current().key; },
    read: () => current().read(),
    change: (update) => current().change(update),
    watch: (changed) => {
      let stop = current().watch(changed);
      const switchTo = () => {
        stop();
        stop = current().watch(changed);
        changed();
      };
      listeners.add(switchTo);
      return () => { listeners.delete(switchTo); stop(); };
    },
  };
}

const receipt = 'maapetit:uid-migration-v2';
const backup = receipt + ':backup';
const ownerKey = receipt + ':owner';
const unassigned = (key: string) => accountKey('unassigned', key);

// Keep both the original browser data and a frozen copy. A storage failure
// aborts before claiming the host file or publishing an edit.
function backupLocal(markKeys: string[]) {
  const localKeys = [...markKeys, ...extraKeys];
  if (!savedText(backup)) {
    const keys = [...localKeys, ...extraKeys.map(unassigned), ...localKeys.map(k => 'shared-base:' + k)];
    saveText(backup, JSON.stringify(Object.fromEntries(keys.map(key => [key, savedText(key)]))));
  }
}

export const legacyDevice = {
  backup: backupLocal,
  done: () => savedText(receipt) !== null,
  owner: () => savedText(ownerKey),
  assign: (account: string) => saveText(ownerKey, account),
  finish: (account: string) => saveText(receipt, account),
  raw: (key: string) => savedText(unassigned(key)) ?? savedText(key),
  mirrored: (key: string) => savedText(key) === savedText('shared-base:' + key) && !savedText(unassigned(key)),
};
