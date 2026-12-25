// SPDX-FileCopyrightText: 2026 wangyupwp
// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-MITNC-1.0

// Submit in the current tab so the HTTPS site can set a first-party HttpOnly cookie.
// The ticket never appears in the URL, referrer or application storage.
export function handoffTarget(origin: unknown, ticket: unknown): string | null {
  if (typeof origin !== 'string' || typeof ticket !== 'string' ||
      !/^[A-Za-z0-9_-]{43}$/.test(ticket)) return null;
  try {
    const url = new URL(origin);
    if (url.protocol !== 'https:' || url.origin !== origin || url.port) return null;
    return url.origin + '/api/session/accept';
  } catch {
    return null;
  }
}

export async function transferPairedBrowser(disposed: () => boolean): Promise<boolean> {
  if (window.location.protocol !== 'http:' || window.top !== window) return false;
  try {
    const res = await fetch('/api/session/prepare', {
      method: 'POST', credentials: 'same-origin', redirect: 'error',
      cache: 'no-store', signal: AbortSignal.timeout(5000),
    });
    if (res.status !== 200) return false;
    const { target, ticket } = await res.json();
    const action = handoffTarget(target, ticket);
    if (!action || disposed()) return false;
    const form = document.createElement('form');
    form.method = 'POST';
    form.action = action;
    const input = document.createElement('input');
    input.type = 'hidden';
    input.name = 'ticket';
    input.value = ticket;
    form.append(input);
    document.body.append(form);
    form.submit();
    form.remove();
    return true;
  } catch {
    // A failed preparation must not invalidate a working LAN session.
    return false;
  }
}
