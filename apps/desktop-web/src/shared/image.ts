/**
 * 图片一律走自定义协议：snapshot.imageBaseUrl + encodeURIComponent(key)。
 * 绝不把外部图片 URL 放进 <img>。
 */

/** 拼接图片 URL；key 为空时返回 null，由调用方走主色占位。 */
export function buildImageUrl(imageBaseUrl: string, key: string | null | undefined): string | null {
  if (!key) return null;
  if (!imageBaseUrl) return null;
  const base = imageBaseUrl.endsWith('/') ? imageBaseUrl : `${imageBaseUrl}/`;
  return `${base}${encodeURIComponent(key)}`;
}

/** 占位首字：取标题第一个非空白字符（忽略常见括号前缀）。 */
export function initialOf(title: string): string {
  const trimmed = title.trim();
  if (!trimmed) return '·';
  const first = Array.from(trimmed)[0] ?? '·';
  return first.toUpperCase();
}

/** 主色块兜底色：后端没给主色时用中性墨色，避免随机魔法色。 */
export function fallbackColor(dominantColor: string | null | undefined): string | undefined {
  if (!dominantColor) return undefined;
  // 只接受 CSS 十六进制颜色，其余一律丢弃，避免把任意文本塞进 style。
  return /^#[0-9a-fA-F]{6}$/.test(dominantColor) ? dominantColor : undefined;
}
