import { useEffect, useRef, useState } from 'react';
import { Loader2, Play } from 'lucide-react';
import { useTranslation } from 'react-i18next';

export function LaunchGameButton({ collapsed }: { collapsed: boolean }) {
  const { i18n } = useTranslation();
  const zh = i18n.language.startsWith('zh');
  const [status, setStatus] = useState('idle');
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const label = status === 'running' ? (zh ? '游戏已运行' : 'Running')
    : status === 'started' ? (zh ? '已启动' : 'Started')
    : status === 'busy' ? (zh ? '启动中…' : 'Starting…')
    : (zh ? '启动游戏' : 'Play');

  async function launch() {
    if (status !== 'idle') return;
    setStatus('busy');
    try {
      const { invoke } = await import('@tauri-apps/api/core');
      const result = await invoke<'started' | 'running' | 'cancelled'>('launch_petit_planet');
      if (result === 'cancelled') {
        setStatus('idle');
        return;
      }
      setStatus(result);
      timer.current = setTimeout(() => setStatus('idle'), 4000);
    } catch (error) {
      setStatus('idle');
      const { message } = await import('@tauri-apps/plugin-dialog');
      await message(String(error) === 'invalid'
        ? (zh ? '请选择游戏安装目录中的 PetitPlanet.exe。' : 'Select PetitPlanet.exe in the game folder.')
        : String(error), { title: zh ? '启动游戏失败' : 'Could not start game', kind: 'error' });
    }
  }

  return (
    <button type="button" disabled={status !== 'idle'} onClick={launch}
      aria-label={label} data-mp-tooltip={collapsed ? label : undefined}
      className="inline-flex h-7 min-w-7 items-center justify-center gap-1 rounded-md px-1.5 text-caption font-medium text-accent hover:bg-accent/10 disabled:opacity-70">
      {status === 'busy' ? <Loader2 className="size-3.5 animate-spin" /> : <Play className="size-3.5" />}
      {!collapsed && <span aria-live="polite">{label}</span>}
    </button>
  );
}
