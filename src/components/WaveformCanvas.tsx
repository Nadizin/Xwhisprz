import { useEffect, useRef, useState } from "react";

interface WaveformCanvasProps {
  bars: number[];
  active: boolean;
  themeKey?: string;
  barCount?: number;
  heightPx?: number;
}

export function WaveformCanvas({
  bars,
  active,
  themeKey,
  barCount = 24,
  heightPx,
}: WaveformCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [sizeTick, setSizeTick] = useState(0);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => {
      setSizeTick((t) => t + 1);
    });
    ro.observe(canvas);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const draw = () => {
      const canvas = canvasRef.current;
      if (!canvas) return;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;

      const styles = getComputedStyle(document.documentElement);
      const activeColor = styles.getPropertyValue("--wave-active").trim() || "#f4f4f5";
      const idleColor = styles.getPropertyValue("--wave-idle").trim() || "#52525b";

      const dpr = window.devicePixelRatio || 1;
      const parentW = canvas.parentElement ? canvas.parentElement.clientWidth - 20 : 0;
      const rect = canvas.getBoundingClientRect();
      const w = Math.max(80, rect.width > 120 ? rect.width : parentW || rect.width || 120);
      const h = Math.max(14, heightPx || rect.height || canvas.clientHeight || 22);
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);

      const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      const gap = w / barCount;
      const barW = Math.max(2, Math.min(3.5, gap * 0.52));
      const cy = h / 2;
      const srcLen = bars.length || 1;

      for (let i = 0; i < barCount; i += 1) {
        const srcIdx = Math.min(srcLen - 1, Math.floor((i / barCount) * srcLen));
        const val = active ? Math.max(0.1, Math.min(1, bars[srcIdx] ?? 0.1)) : 0.1;
        const amp = reducedMotion ? Math.max(0.16, Math.min(1, val)) : val;
        const bh = Math.max(2.5, amp * (h - 3));
        const x = i * gap + (gap - barW) / 2;
        const y = cy - bh / 2;
        ctx.fillStyle = val > 0.2 ? activeColor : idleColor;
        ctx.beginPath();
        ctx.roundRect(x, y, barW, bh, barW / 2);
        ctx.fill();
      }
    };

    draw();
    const raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [bars, active, themeKey, barCount, heightPx, sizeTick]);

  return (
    <canvas
      ref={canvasRef}
      className="pill-wave-canvas"
      style={{ width: "100%", height: heightPx ? `${heightPx}px` : undefined }}
      aria-hidden="true"
    />
  );
}
