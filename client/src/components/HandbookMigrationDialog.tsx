import { useEffect, useRef, useState } from 'react';
import { useMigration } from '@/flows/handbookMigration';

export function HandbookMigrationDialog() {
  const choice = useMigration(s => s.choice);
  const [selected, setSelected] = useState('');
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (choice) {
      setSelected('');
      ref.current?.showModal();
    }
  }, [choice]);
  if (!choice) return null;
  return (
    <dialog ref={ref} aria-labelledby="migration-title" onCancel={() => choice.choose(null)}
      className="m-auto w-[min(92vw,440px)] rounded-2xl bg-white p-6 text-slate-800 shadow-xl backdrop:bg-black/40 dark:bg-slate-900 dark:text-slate-100">
      <h2 id="migration-title" className="text-lg font-semibold">旧图鉴数据归属</h2>
      <p className="my-3 text-sm leading-6">旧版数据没有记录 UID。请选择接收旧收集标记、作物等级与保底、花卉库存和账本的账号。迁移前会自动备份，已有记录优先。</p>
      <select aria-label="接收账号" className="w-full rounded-lg border bg-inherit p-2" value={selected}
        onChange={event => setSelected(event.target.value)}>
        <option value="">请选择游戏账号</option>
        {choice.accounts.map(key => <option key={key} value={key}>{key}</option>)}
      </select>
      <p className="mt-3 text-sm">旧共享数据只能分配一次。选择稍后处理，下次启动再询问。</p>
      <div className="mt-6 flex justify-end gap-3">
        <button onClick={() => choice.choose(null)}>稍后处理</button>
        <button disabled={!selected} className="rounded-lg bg-blue-600 px-4 py-2 text-white disabled:opacity-40"
          onClick={() => choice.choose(selected)}>备份并迁移</button>
      </div>
    </dialog>
  );
}
