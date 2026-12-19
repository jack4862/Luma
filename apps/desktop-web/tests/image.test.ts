import { describe, expect, it } from 'vitest';
import { buildImageUrl, fallbackColor, initialOf } from '../src/shared/image';

describe('buildImageUrl', () => {
  it('只拼自定义协议并对 key 编码', () => {
    expect(buildImageUrl('http://luma-image.localhost/', 'poster/w500.jpg')).toBe(
      'http://luma-image.localhost/poster%2Fw500.jpg',
    );
  });

  it('基址缺少结尾斜杠时补上', () => {
    expect(buildImageUrl('http://luma-image.localhost', 'abc')).toBe('http://luma-image.localhost/abc');
  });

  it('key 或基址为空时返回 null', () => {
    expect(buildImageUrl('http://luma-image.localhost/', null)).toBeNull();
    expect(buildImageUrl('http://luma-image.localhost/', '')).toBeNull();
    expect(buildImageUrl('', 'abc')).toBeNull();
  });
});

describe('initialOf', () => {
  it('取第一个非空白字符', () => {
    expect(initialOf('  盗梦空间')).toBe('盗');
    expect(initialOf('inception')).toBe('I');
  });

  it('空标题返回占位符', () => {
    expect(initialOf('   ')).toBe('·');
  });
});

describe('fallbackColor', () => {
  it('只接受六位十六进制颜色', () => {
    expect(fallbackColor('#AABBCC')).toBe('#AABBCC');
    expect(fallbackColor('red')).toBeUndefined();
    expect(fallbackColor('#ABC')).toBeUndefined();
    expect(fallbackColor(null)).toBeUndefined();
    expect(fallbackColor(undefined)).toBeUndefined();
  });
});
