export type Effect = "rings" | "waves" | "ascii";
type Pointer = { x: number; y: number; active: boolean; pullX?: number; pullY?: number };
type Painter = (
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  time: number,
  pointer: Pointer,
  tone: string,
  accent: string,
) => void;

// Independently written from the publicly described behavior.
const rings: Painter = (ctx, width, height, time, pointer, tone, accent) => {
  const step = Math.max(17, Math.sqrt((width * height) / 900));
  const radius = Math.min(width, height) * 0.28;
  for (let row = 0; row * step < height; row++) {
    for (let column = 0; column * step < width; column++) {
      const seed = row * 41.37 + column * 17.63;
      const angle = seed + 0.2 * time;
      let x = (column + 0.5 + Math.sin(seed) * 0.32) * step;
      let y = (row + 0.5 + Math.cos(seed) * 0.32) * step;
      const dx = x - pointer.x;
      const dy = y - pointer.y;
      const distance = Math.hypot(dx, dy);
      const light = pointer.active
        ? Math.max(0, 1 - Math.abs(distance - radius) / 34)
        : 0;
      if (distance > 0) {
        x += (dx / distance) * light * 12;
        y += (dy / distance) * light * 12;
      }
      ctx.globalAlpha = 0.25 + 0.64 * light;
      ctx.strokeStyle = light > 0.3 ? accent : tone;
      ctx.lineWidth = 2 + light;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(x, y);
      ctx.lineTo(
        x + Math.cos(angle) * (5 + light * 5),
        y + Math.sin(angle) * (5 + light * 5),
      );
      ctx.stroke();
    }
  }
  ctx.globalAlpha = 1;
};

const glyphs = ".:+x*#%@";
const waves: Painter = (ctx, width, height, time, pointer, tone, accent) => {
  const step = Math.max(15, Math.sqrt((width * height) / 1200));
  ctx.font = `700 ${Math.max(14, Math.round(step * 0.96))}px monospace`;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  for (let y = step / 2; y < height; y += step) {
    for (let x = step / 2; x < width; x += step) {
      let wave =
        Math.sin(x * 0.03 + y * 0.047 - time * 1.9) +
        0.65 * Math.sin(x * 0.019 - y * 0.059 + time);
      if (pointer.active) {
        const distance = Math.hypot(x - pointer.x, y - pointer.y);
        wave +=
          1.7 *
          Math.cos(distance * 0.077 - time * 3.8) *
          Math.max(0, 1 - distance / 185);
      }
      const strength = Math.min(1, Math.max(0, (wave + 1.8) / 3.7));
      ctx.fillStyle = strength > 0.69 ? accent : tone;
      ctx.globalAlpha = 0.36 + strength * 0.64;
      ctx.fillText(
        glyphs[Math.round(strength * (glyphs.length - 1))],
        x,
        y + wave * 1.6,
      );
    }
  }
  ctx.globalAlpha = 1;
};

const hoverGlyphs = [
  "AJRVXKZ0379",
  "ΔΘΛΞΠΣΦΨΩαβγλμξπφω",
  "ЖДЗИФЦЧШЩЮЯБГЛ",
  "アイカキクサシスセソタツナネハフミメモラリルレロワン",
  "∑∫∂∇∞√≠±⊕×∴",
].join("");
const ascii: Painter = (ctx, width, height, time, pointer) => {
  if (!pointer.active) return;
  const radius = Math.min(110, Math.min(width, height) * 0.19);
  const reach = radius * 1.32;
  const pullX = pointer.pullX ?? 0;
  const pullY = pointer.pullY ?? 0;
  const columnWidth = 10;
  const rowHeight = 14;
  ctx.font = '500 13px Consolas, "MS Gothic", "Segoe UI Symbol", monospace';
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillStyle = "#595959";

  // The boundary moves through the fixed grid. A cell is either inside or outside.
  ctx.globalAlpha = 1;
  const firstRow = Math.max(0, Math.floor((pointer.y - reach) / rowHeight));
  const firstColumn = Math.max(0, Math.floor((pointer.x - reach) / columnWidth));
  const lastRow = Math.ceil(Math.min(height, pointer.y + reach) / rowHeight);
  const lastColumn = Math.ceil(Math.min(width, pointer.x + reach) / columnWidth);
  for (let row = firstRow; row < lastRow; row++) {
    const y = (row + 0.5) * rowHeight;
    for (let column = firstColumn; column < lastColumn; column++) {
      const x = (column + 0.5) * columnWidth;
      const dx = x - pointer.x;
      const dy = y - pointer.y;
      const distance = Math.hypot(dx, dy);
      if (distance > reach) continue;
      if (distance > radius * 0.68) {
        const angle = Math.atan2(dy, dx);
        const ripple = 0.09 * Math.sin(3 * angle - time * 2.2)
          + 0.055 * Math.cos(5 * angle + time * 1.7);
        const stretch = (dx * pullX + dy * pullY) / distance;
        if (distance > radius * (1 + ripple + stretch)) continue;
      }
      const seed = (row * 73856093) ^ (column * 19349663);
      const glyph = hoverGlyphs[(seed >>> 0) % hoverGlyphs.length];
      ctx.fillText(glyph, x, y, columnWidth - 1);
    }
  }
};

export const painters: Record<Effect, Painter> = { rings, waves, ascii };
