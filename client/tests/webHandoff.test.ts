// SPDX-FileCopyrightText: 2026 wangyupwp
// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-MITNC-1.0

import { describe, expect, it } from 'vitest';
import { handoffTarget } from '@/utils/webHandoff';

describe('LAN to public session transfer', () => {
  const ticket = 'X'.repeat(43);
  it('uses only the configured HTTPS origin and keeps the secret out of the URL', () => {
    expect(handoffTarget('https://web.example.org', ticket)).toBe('https://web.example.org/api/session/accept');
  });
  it.each(['http://web.example.org', 'https://user@web.example.org',
    'https://web.example.org/path', 'https://web.example.org:444', 'https://web.example.org?q=a',
    'javascript:alert(1)', ''])('rejects %s', origin => {
    expect(handoffTarget(origin, ticket)).toBeNull();
  });
  it('rejects invalid tickets', () => {
    expect(handoffTarget('https://web.example.org', 'short')).toBeNull();
  });
});
