import * as semver from 'semver';

export function splitForkVersion(raw: string) {
  const text = raw.replace(/^v/i, '');
  const match = /^(.*)-r(0|[1-9]\d{0,9})$/.exec(text);
  return { upstream: match?.[1] ?? text, revision: Number(match?.[2] ?? 0) };
}

// Numeric sort fields keep alpha builds below the corresponding public beta.
export function releaseKey(base: string) {
  return base.replace(/-beta\.?(\d+)(?:-a(\d+))?$/, (_, beta, alpha) =>
    `-beta.${beta}.${alpha === undefined ? '1' : '0.' + alpha}`);
}

export function isForkRelease(tag: string): boolean {
  const { upstream, revision } = splitForkVersion(tag);
  return /^v?\d+\.\d+\.\d+(?:-beta\.?(?:0|[1-9]\d*)(?:-a(?:0|[1-9]\d*))?|-rc\.\d+)?(?:-r(?:0|[1-9]\d{0,9}))?$/.test(tag)
    && revision <= 0xffffffff && semver.valid(upstream) === upstream;
}

export function isDebugVersion(version: string | undefined): boolean {
  if (!version) return false;
  if (version === 'DEBUG_VERSION') return true;

  if (isForkRelease(version)) return false;
  const normalized = splitForkVersion(version).upstream;

  // 优先尝试完整解析（保留预发布标签如 -ci.123、-beta.1）
  const parsed = semver.parse(normalized);
  if (parsed) {
    if (parsed.prerelease.length > 0) {
      const UPDATEABLE_TAGS = ['beta', 'rc'];
      const isUpdateable = parsed.prerelease.some(
        (tag) => typeof tag === 'string' && UPDATEABLE_TAGS.includes(tag),
      );
      return !isUpdateable;
    }
    return false;
  }

  return false;
}

/**
 * 比较版本号（使用 semver 库处理预发布版本）
 * @returns 正数表示 v1 > v2，负数表示 v1 < v2，0 表示相等
 */
export function compareVersions(v1: string, v2: string): number {
  // 移除 v 前缀
  const normalize = (v: string) => v.replace(/^v/i, '');

  const normalized1 = normalize(v1);
  const normalized2 = normalize(v2);

  // 优先尝试直接解析为有效的 semver 版本（保留预发布标签如 -beta.1）
  const valid1 = semver.valid(normalized1);
  const valid2 = semver.valid(normalized2);

  if (valid1 && valid2) {
    // 两个都是有效的 semver 版本，直接比较
    // semver 规范：1.6.0 > 1.6.0-beta.1（正式版大于预发布版）
    const a = splitForkVersion(valid1);
    const b = splitForkVersion(valid2);
    if (isForkRelease(valid1) && isForkRelease(valid2)) {
      return semver.compare(releaseKey(a.upstream), releaseKey(b.upstream)) || Math.sign(a.revision - b.revision);
    }
    return semver.compare(valid1, valid2);
  }

  // 如果有一个不是有效的 semver，尝试用 coerce 解析（会丢失预发布标签）
  const coerced1 = valid1 || semver.coerce(normalized1)?.version;
  const coerced2 = valid2 || semver.coerce(normalized2)?.version;

  if (coerced1 && coerced2) {
    return semver.compare(coerced1, coerced2);
  }

  // 如果 semver 完全无法解析，回退到字符串比较
  return normalized1.localeCompare(normalized2);
}
