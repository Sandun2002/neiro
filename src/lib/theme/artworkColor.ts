const colorCache = new Map<string, string>();
const MAX_CACHE = 40;

function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  r /= 255;
  g /= 255;
  b /= 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = 0;
  if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
  else if (max === g) h = (b - r) / d + 2;
  else h = (r - g) / d + 4;
  return [h * 60, s, l];
}

export async function extractTrackTint(url: string | null | undefined): Promise<string | null> {
  if (!url) return null;
  const cached = colorCache.get(url);
  if (cached) return cached;

  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.referrerPolicy = "no-referrer";
    img.onload = () => {
      try {
        const canvas = document.createElement("canvas");
        canvas.width = 24;
        canvas.height = 24;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        if (!ctx) return resolve(null);
        ctx.drawImage(img, 0, 0, 24, 24);
        const { data } = ctx.getImageData(0, 0, 24, 24);

        let rSum = 0;
        let gSum = 0;
        let bSum = 0;
        let weightSum = 0;
        for (let i = 0; i < data.length; i += 4) {
          const r = data[i];
          const g = data[i + 1];
          const b = data[i + 2];
          const a = data[i + 3];
          if (a < 180) continue;
          const [, s, l] = rgbToHsl(r, g, b);
          if (l < 0.08 || l > 0.92) continue;
          const w = 0.25 + s * 1.5;
          rSum += r * w;
          gSum += g * w;
          bSum += b * w;
          weightSum += w;
        }
        if (weightSum < 1) return resolve(null);
        const [h, s] = rgbToHsl(rSum / weightSum, gSum / weightSum, bSum / weightSum);
        const clampedS = Math.round(Math.min(46, Math.max(22, s * 100)));
        const color = `hsl(${Math.round(h)} ${clampedS}% 38%)`;
        if (colorCache.size >= MAX_CACHE) {
          const firstKey = colorCache.keys().next().value;
          if (firstKey) colorCache.delete(firstKey);
        }
        colorCache.set(url, color);
        resolve(color);
      } catch {
        resolve(null);
      }
    };
    img.onerror = () => resolve(null);
    img.src = url;
  });
}
