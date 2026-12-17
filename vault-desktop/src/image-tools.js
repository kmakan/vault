// Сжатие изображений (аватары/вложения) — root-примитив без импортов.
// ── Картинки ───────────────────────────────────────────────────
export async function shrinkAvatar(dataUrl) {
  if (!dataUrl) return '';
  if (dataUrl.length <= 8192) return dataUrl;
  try {
    const img = new Image();
    await new Promise((res, rej) => { img.onload = res; img.onerror = rej; img.src = dataUrl; });
    const canvas = document.createElement('canvas');
    canvas.width = 64; canvas.height = 64;
    const ctx2d = canvas.getContext('2d');
    ctx2d.drawImage(img, 0, 0, 64, 64);
    const small = canvas.toDataURL('image/jpeg', 0.7);
    // Берём сжатый только если он реально получился и меньше оригинала.
    if (small && small.length > 0 && small.length < dataUrl.length) return small;
    return dataUrl; // сжатие не помогло — шлём оригинал, не роняем аватар
  } catch (e) {
    return dataUrl; // canvas недоступен — шлём оригинал, не роняем аватар
  }
}

// Центр-масштаб до maxSide по большей стороне, JPEG q. Возвращает dataURL.
export function compressImage(dataUrl, maxSide, quality) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      const side = Math.max(img.width, img.height);
      if (side <= maxSide) { resolve(null); return; } // сжатие не нужно
      const scale = maxSide / side;
      const canvas = document.createElement('canvas');
      canvas.width = Math.round(img.width * scale);
      canvas.height = Math.round(img.height * scale);
      canvas.getContext('2d').drawImage(img, 0, 0, canvas.width, canvas.height);
      resolve(canvas.toDataURL('image/jpeg', quality));
    };
    img.onerror = () => reject(new Error('image decode failed'));
    img.src = dataUrl;
  });
}

