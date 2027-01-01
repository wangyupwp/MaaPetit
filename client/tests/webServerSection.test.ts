import { describe, expect, it } from 'vitest';
import {
  getAddressOptions,
  parsePreferredPort,
  getRuntimePublicAddress,
  isPublicOriginPendingRestart,
  normalizePublicOrigin,
  type WebServerInfo,
} from '@/features/settings/WebServerSection';

const info: WebServerInfo = {
  running: true,
  port: 27603,
  allowLanAccess: true,
  lanAddresses: [
    { ip: '192.168.1.5', name: 'Wi-Fi' },
    { ip: '10.0.0.2', name: 'Ethernet' },
  ],
};

describe('Web server addresses', () => {
  it('preserves the recommendation and uses the bound port for all interfaces', () => {
    expect(getAddressOptions(info)).toEqual([
      { value: '192.168.1.5', label: 'http://192.168.1.5:27603', description: 'Wi-Fi' },
      { value: '10.0.0.2', label: 'http://10.0.0.2:27603', description: 'Ethernet' },
    ]);
  });

  it('only offers loopback for local listeners or when no LAN IP is available', () => {
    for (const override of [{ allowLanAccess: false }, { lanAddresses: [] }]) {
      expect(getAddressOptions({ ...info, ...override }).map(o => o.label))
        .toEqual(['http://127.0.0.1:27603']);
    }
  });

  it('never advertises a configured address while stopped or loading', () => {
    expect(getAddressOptions(null)).toEqual([]);
    expect(getAddressOptions({ ...info, running: false, port: null })).toEqual([]);
  });

  it.each([26000, 29999])('advertises the actual random port %i', port => {
    expect(getAddressOptions({ ...info, port })[0].label).toBe('http://192.168.1.5:' + port);
  });
});

describe('preferred Web port', () => {
  it('clears the preference or accepts an explicit TCP port', () => {
    expect(parsePreferredPort('')).toBe(0);
    expect(parsePreferredPort('13701')).toBe(13701);
    expect(parsePreferredPort('65535')).toBe(65535);
  });
  it.each(['0', '-1', '65536', '2.1', '1e3', '26abc'])('rejects %s', (raw) => {
    expect(parsePreferredPort(raw)).toBeNull();
  });

  it('shows only the running effective public origin and flags pending config separately', () => {
    const runningInfo: WebServerInfo = {
      ...info,
      effectivePublicOrigin: null,
      publicOriginSource: 'none',
    };
    expect(getRuntimePublicAddress(runningInfo)).toBeNull();
    expect(getRuntimePublicAddress(null)).toBeNull();
    expect(getRuntimePublicAddress({ ...runningInfo, effectivePublicOrigin: 'https://live.example.com' }))
      .toBe('https://live.example.com');

    // Configured but not restarted: must not be advertised as the current address.
    expect(isPublicOriginPendingRestart({
      configured: 'https://pending.example.com',
      originConfigured: true,
      invalid: false,
      runtimeAddress: getRuntimePublicAddress(runningInfo),
      info: runningInfo,
    })).toBe(true);

    // Config matches running value after restart: no pending flag.
    const activeInfo: WebServerInfo = {
      ...runningInfo,
      effectivePublicOrigin: 'https://pending.example.com',
      publicOriginSource: 'config',
    };
    expect(isPublicOriginPendingRestart({
      configured: 'https://pending.example.com',
      originConfigured: true,
      invalid: false,
      runtimeAddress: getRuntimePublicAddress(activeInfo),
      info: activeInfo,
    })).toBe(false);

    // Legacy config absent + env fallback active: env pill explains the runtime value,
    // not a pending restart.
    const envInfo: WebServerInfo = {
      ...runningInfo,
      effectivePublicOrigin: 'https://env.example.com',
      publicOriginSource: 'env',
    };
    expect(isPublicOriginPendingRestart({
      configured: '',
      originConfigured: false,
      invalid: false,
      runtimeAddress: getRuntimePublicAddress(envInfo),
      info: envInfo,
    })).toBe(false);

    // Clicking "disable public trust (ignore env var)" writes an explicit empty marker;
    // it is pending until restart clears the env-sourced runtime value.
    expect(isPublicOriginPendingRestart({
      configured: '',
      originConfigured: true,
      invalid: false,
      runtimeAddress: getRuntimePublicAddress(envInfo),
      info: envInfo,
    })).toBe(true);
  });

  it('treats empty configured origin and disabled runtime as the same null state', () => {
    expect(normalizePublicOrigin('')).toBeNull();
    expect(normalizePublicOrigin('   ')).toBeNull();
    expect(normalizePublicOrigin('not-a-url')).toBeNull();
    expect(normalizePublicOrigin('https://*.example.com')).toBeNull();
    expect(normalizePublicOrigin('http://127.0.0.1:12701')).toBeNull();
    expect(normalizePublicOrigin('http://localhost:12701')).toBeNull();
    expect(normalizePublicOrigin('http://[::1]:12701')).toBeNull();
    // DNS root dots on special-purpose loopback hosts must not slip through.
    expect(normalizePublicOrigin('https://localhost.')).toBeNull();
    expect(normalizePublicOrigin('https://printer.localhost.')).toBeNull();
    expect(normalizePublicOrigin('https://127.0.0.1.')).toBeNull();
    expect(normalizePublicOrigin('https://[::1].')).toBeNull();
    expect(normalizePublicOrigin('https://maa.example.com:443/')).toBe('https://maa.example.com');
    expect(normalizePublicOrigin('https://maa.example.com:8443')).toBe('https://maa.example.com:8443');
    // Trailing dot is a distinct browser Origin, never folded into the bare domain.
    expect(normalizePublicOrigin('https://maa.example.com.')).toBe('https://maa.example.com.');
    expect(normalizePublicOrigin('https://[2001:db8::1]')).toBe('https://[2001:db8::1]');

    const disabledInfo: WebServerInfo = {
      ...info,
      effectivePublicOrigin: null,
      publicOriginSource: 'none',
    };
    expect(getRuntimePublicAddress(disabledInfo)).toBeNull();
    // Explicitly cleared + restarted: must NOT keep showing "pending restart".
    expect(isPublicOriginPendingRestart({
      configured: '',
      originConfigured: true,
      invalid: false,
      runtimeAddress: getRuntimePublicAddress(disabledInfo),
      info: disabledInfo,
    })).toBe(false);
  });
});
