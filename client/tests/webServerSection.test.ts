import { describe, expect, it } from 'vitest';
import {
  getAddressOptions,
  parsePreferredPort,
  type WebServerInfo,
} from '@/components/settings/WebServerSection';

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
});
