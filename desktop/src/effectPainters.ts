export type Effect = "rings" | "waves" | "ascii";
type Pointer = { x: number; y: number; active: boolean; pullX?: number; pullY?: number; ripples?: Ripple[]; ink?: string; rippleInk?: string };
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
export type Ripple = {
  x: number;
  y: number;
  start: number;
  lobes: number;
  angle: number;
  rotation: number;
  spacing: number;
};

export function createRipple(x: number, y: number, start: number, previousLobes?: number): Ripple {
  // Pick the shape once per click so the contour moves smoothly between frames.
  let lobes = 3 + Math.floor(Math.random() * 5);
  if (lobes === previousLobes) lobes = lobes === 7 ? 3 : lobes + 1;
  return {
    x, y, start, lobes,
    angle: Math.random() * Math.PI * 2,
    rotation: (Math.random() < 0.5 ? -1 : 1) * (0.6 + Math.random() * 0.8),
    spacing: 24 + Math.random() * 12,
  };
}
export const rippleDuration = 0.7;

const ascii: Painter = (ctx, width, height, time, pointer) => {
  if (!pointer.active && !pointer.ripples?.length) return;
  const radius = Math.min(110, Math.min(width, height) * 0.19);
  const pullX = pointer.pullX ?? 0;
  const pullY = pointer.pullY ?? 0;
  const columnWidth = 10;
  const rowHeight = 14;
  ctx.font = '500 13px Consolas, "MS Gothic", "Segoe UI Symbol", monospace';
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.globalAlpha = 1;

  // Both effects reveal the same stationary cells, with no per-letter fading.
  function reveal(cx: number, cy: number, reach: number, inside: (distance: number, dx: number, dy: number) => boolean) {
    const firstRow = Math.max(0, Math.floor((cy - reach) / rowHeight));
    const firstColumn = Math.max(0, Math.floor((cx - reach) / columnWidth));
    const lastRow = Math.ceil(Math.min(height, cy + reach) / rowHeight);
    const lastColumn = Math.ceil(Math.min(width, cx + reach) / columnWidth);
    for (let row = firstRow; row < lastRow; row++) {
      const y = (row + 0.5) * rowHeight;
      for (let column = firstColumn; column < lastColumn; column++) {
        const x = (column + 0.5) * columnWidth;
        const dx = x - cx;
        const dy = y - cy;
        const distance = Math.sqrt(dx * dx + dy * dy);
        if (distance > reach || !inside(distance, dx, dy)) continue;
        const seed = (row * 73856093) ^ (column * 19349663);
        ctx.fillText(hoverGlyphs[(seed >>> 0) % hoverGlyphs.length], x, y, columnWidth - 1);
      }
    }
  }

  ctx.fillStyle = pointer.ink || "#595959";
  if (pointer.active) {
    reveal(pointer.x, pointer.y, radius * 1.32, (distance, dx, dy) => {
      if (distance <= radius * 0.68) return true;
      const angle = Math.atan2(dy, dx);
      const ripple = 0.09 * Math.sin(3 * angle - time * 2.2)
        + 0.055 * Math.cos(5 * angle + time * 1.7);
      const stretch = (dx * pullX + dy * pullY) / distance;
      return distance <= radius * (1 + ripple + stretch);
    });
  }

  const waves = pointer.ripples ?? [];
  if (!waves.length) return;
  ctx.fillStyle = pointer.rippleInk || pointer.ink || "#646464";

  // Blend nearby contours in the same fixed grid, drawing each wave cell once.
  const fields = waves.length > 1 ? new Map<number, number>() : undefined;
  const columns = Math.ceil(width / columnWidth);
  const blend = 44;
  for (const wave of waves) {
    const progress = (time - wave.start) / rippleDuration;
    if (progress < 0 || progress >= 1) continue;
    // The click starts as a filled patch at the scale of the hover blob.
    // As its center opens, the filled patch breaks into two outward waves.
    const startRadius = radius * 0.8;
    const endRadius = 10 + Math.min(190, Math.max(width, height) * 0.25);
    const crest = startRadius + (endRadius - startRadius) * progress * (2 - progress);
    const thickness = 17 * (1 - progress);
    const amplitude = Math.min(20, crest * 0.15);
    const phase = progress * Math.PI * 2 * wave.rotation;
    const opening = Math.min(1, progress / 0.28);
    const margin = fields ? blend / 4 : 0;
    const reach = amplitude + thickness + margin;
    reveal(wave.x, wave.y, crest + reach, (distance, dx, dy) => {
      if (opening === 1 && distance < crest - reach - wave.spacing) return false;
      const angle = Math.atan2(dy, dx) + wave.angle;
      const bend = amplitude * (
        0.7 * Math.sin(wave.lobes * angle - phase) +
        0.3 * Math.cos((wave.lobes + 3) * angle + phase)
      );
      const edge = crest + bend;
      const behind = edge - distance;
      let field = Math.min(Math.abs(behind) - thickness, Math.abs(behind - wave.spacing) - thickness * 0.55);
      if (opening < 1) {
        field = Math.min(field, Math.max(-behind - thickness, (edge - thickness) * opening ** 2 - distance));
      }
      if (!fields) return field < 0;
      const cell = Math.floor((wave.y + dy) / rowHeight) * columns + Math.floor((wave.x + dx) / columnWidth);
      const previous = fields.get(cell);
      if (previous !== undefined) {
        if (previous < 0) return false;
        const overlap = Math.max(0, blend - Math.abs(previous - field));
        field = Math.min(previous, field) - overlap ** 2 / (4 * blend);
      }
      fields.set(cell, field);
      return field < 0;
    });
  }
};

export const painters: Record<Effect, Painter> = { rings, waves, ascii };
