import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ChevronDown, RotateCw } from 'lucide-react';
import { SwitchButton } from '@/components/ui/FormControls';

type Settings = {
  enabled: boolean; server: string; serverPort: number; domain: string;
  remotePort: number; autoStart: boolean; reconnect: boolean;
};
type Status = {
  profile: { settings: Settings; hasToken: boolean } | null;
  available: boolean; phase: string; log: string[];
};
async function call(action: string, settings?: Settings, token?: string) {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<Status>('frpc_control', { action, settings, token });
}

export function FrpcSettings() {
  const { t, i18n } = useTranslation();
  const zh = i18n.language.startsWith('zh');
  const tr = (cn: string, en: string) => zh ? cn : en;
  const [draft, set] = useState<Settings>();
  const [saved, setSaved] = useState<Settings>();
  const [status, update] = useState<Status>();
  const [open, expand] = useState(false);
  const [busy, wait] = useState(false);
  const [token, setToken] = useState('');
  const [stored, hasToken] = useState(false);
  const [error, fail] = useState('');
  const [note, notify] = useState('');
  const labels: Record<string, string> = {
    online: tr('转发已注册', 'Registered'), stopped: tr('已停止', 'Stopped'),
    starting: tr('连接中', 'Connecting'), registering: tr('注册中', 'Registering'),
    offline: tr('已离线', 'Offline'), retrying: tr('等待重连', 'Retrying'),
    failed: tr('连接或注册失败', 'Connection or registration failed'),
    vault: tr('无法读取或保存本机加密配置，请检查设备和配置目录权限', 'Check the device and configuration directory permissions'),
    unreachable: tr('无法连接控制端口', 'Control port unreachable'),
    binary: tr('内置 FRPC 缺失或校验失败', 'Missing or invalid FRPC binary'),
    token: tr('请填写 Token，更换服务器后需重新输入', 'Enter a token for this server'),
    invalid: tr('检查地址和端口，域名不含协议或路径', 'Check addresses and ports. Enter hostnames only.'),
    lan: tr('请启用上方服务和局域网访问并重启应用', 'Enable Web and LAN access above, then restart'),
    unsupported: tr('仅支持 Windows x64', 'Windows x64 only'),
    error: tr('操作失败，请检查 FRPC 配置', 'Check the FRPC configuration'),
  };
  function apply(s: Status) {
    update(s);
    if (s.profile) {
      set(s.profile.settings);
      setSaved(s.profile.settings);
      hasToken(s.profile.hasToken);
    }
  }
  useEffect(() => {
    let live = true;
    const poll = async (first: boolean) => {
      try {
        const next = await call(first ? 'load' : 'status');
        if (live) apply(next);
      } catch (e) { if (live) fail(String(e)); }
    };
    void poll(true);
    const timer = setInterval(() => void poll(false), 3000);
    return () => { live = false; clearInterval(timer); };
  }, []);
  const dirty = token.length > 0 || JSON.stringify(draft) !== JSON.stringify(saved);
  async function run(action: string) {
    wait(true); fail(''); notify('');
    try {
      const next = await call(action, ['test', 'save'].includes(action) ? draft : undefined,
        action === 'save' ? token : undefined);
      if (action === 'test') {
        update(next);
        notify(tr('控制端口可达，尚未验证 Token', 'TCP reachable. Token not tested.'));
      } else {
        apply(next);
        if (action === 'save') {
          setToken('');
          notify(tr('设置已保存', 'Saved'));
        }
      }
    } catch (e) {
      fail(String(e));
    } finally { wait(false); }
  }
  if (error === 'unsupported') return null;
  const phase = status?.phase ?? 'stopped';
  const fields = [
    ['server', tr('服务器地址', 'Server')], ['serverPort', tr('控制端口', 'Control port')],
    ['domain', tr('公网域名', 'Public hostname')], ['remotePort', tr('远程端口', 'Remote port')],
  ] as const;
  return (
    <div className="mp-card overflow-hidden">
      <div className="mp-set-row">
        <button type="button" className="mp-set-row-label flex items-center gap-2"
          aria-expanded={open} onClick={() => expand(!open)}>
          <ChevronDown size={16} className={open ? 'rotate-180' : ''} />
          {t('webserver.frpc')}
          <span className={phase === 'online' ? 'mp-pill mp-pill-ok' : 'mp-pill mp-pill-neutral'}>
            {labels[phase] ?? phase}
          </span>
        </button>
        {draft && <SwitchButton ariaLabel={t('webserver.frpc')} value={draft.enabled}
          onChange={enabled => { if (!busy) { set({ ...draft, enabled }); expand(true); } }} />}
      </div>
      {error && <p role="alert" className="px-4 py-2 text-sm text-error">{labels[error] ?? labels.error}</p>}
      {open && draft && <fieldset disabled={busy} className="space-y-4 border-t border-border p-4 text-sm">
        {!status?.available && <p className="text-warning">{labels.lan}</p>}
        <div className="grid gap-3 @lg:grid-cols-[2fr_1fr]">
          {fields.map(([key, label]) => {
            const port = typeof draft[key] === 'number';
            return <label key={key} className="grid gap-1.5">{label}
              <input type={port ? 'number' : 'text'} className="mp-input mp-control-sm min-w-0 w-full"
                min={port ? 1 : undefined} max={port ? 65535 : undefined}
                value={draft[key] || ''} onChange={e => set({ ...draft,
                  [key]: port ? Number(e.target.value) : e.target.value.trim() })} />
            </label>;
          })}
        </div>
        <label className="grid gap-1.5">Token
          <input type="password" autoComplete="new-password" className="mp-input mp-control-sm w-full"
            placeholder={stored ? tr('已绑定本机，同一服务器留空保留', 'Protected on this PC. Leave blank to keep for the same server.') : ''}
            value={token} onChange={e => setToken(e.target.value)} />
        </label>
        <div className="flex flex-wrap gap-5">
          <SwitchButton ariaLabel={tr('随应用启动', 'Auto-start')} value={draft.autoStart}
            onChange={autoStart => set({ ...draft, autoStart })} />
          {tr('随应用启动', 'Auto-start')}
          <SwitchButton ariaLabel={tr('断线重连', 'Reconnect')} value={draft.reconnect}
            onChange={reconnect => set({ ...draft, reconnect })} />
          {tr('断线重连', 'Reconnect')}
        </div>
        <p className="text-xs leading-5 text-text-secondary">
          {tr('Token 由本机加密，能读取配置目录的本机账户可使用。仅限内网配对。切换前请停止旧映射，限制远程端口仅供反向代理访问。保存后生效。',
            'Local accounts with access to this directory can use the device-protected token. LAN pairing only. Stop the old mapping and restrict the remote port to the proxy. Save to apply changes.')}
        </p>
        <div className="flex flex-wrap gap-2">
          <button type="button" className="mp-btn mp-btn-sm mp-btn-primary" onClick={() => run('save')}>
            {draft.enabled ? tr('保存并连接', 'Save and connect') : tr('保存并停用', 'Save and disable')}
          </button>
          <button type="button" className="mp-btn mp-btn-sm" onClick={() => run('test')}>{tr('测试端口', 'Test port')}</button>
          <button type="button" className="mp-btn mp-btn-sm" disabled={dirty || !saved?.enabled} onClick={() => run('start')}>
            <RotateCw size={14} />{tr('重新连接', 'Reconnect')}
          </button>
          <button type="button" className="mp-btn mp-btn-sm" onClick={() => run('stop')}>{tr('暂时停止', 'Stop')}</button>
        </div>
        {note && <p role="status">{note}</p>}
        <details><summary className="cursor-pointer">{tr('运行日志', 'Event log')}</summary>
          <div className="mt-2 max-h-36 overflow-auto font-mono text-xs">
            {status?.log.slice().reverse().map((entry, i) => {
              const [stamp, event] = entry.split(' ');
              return <p key={i}>{new Date(Number(stamp) * 1000).toLocaleTimeString()} · {labels[event] ?? event}</p>;
            })}
          </div>
        </details>
      </fieldset>}
    </div>
  );
}
