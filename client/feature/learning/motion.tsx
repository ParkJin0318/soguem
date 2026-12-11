import { useEffect, useRef } from "react";
import "./motion.css";

export { ProgressRing, riseStyle, useFresh } from "../../core/designsystem/index.ts";

const CONFETTI_MS = 3_200;
const GRAVITY = 0.42;
const DRAG = 0.985;
const CANNONS: readonly { at: number; pieces: number; x: number; angle: number }[] = [
  { at: 0, pieces: 62, x: 0.18, angle: -62 },
  { at: 110, pieces: 62, x: 0.82, angle: -118 },
  { at: 260, pieces: 56, x: 0.5, angle: -90 },
];
const CONFETTI_TOKENS = ["--identity-pink", "--identity-orange", "--identity-yellow", "--identity-green", "--identity-cyan", "--identity-blue", "--identity-purple"];

interface Piece {
  x: number;
  y: number;
  vx: number;
  vy: number;
  size: number;
  spin: number;
  turn: number;
  color: string;
  from: number;
}

export function Confetti(props: { fire: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const node = canvas.current;
    if (props.fire === 0 || node === null) return undefined;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return undefined;
    const context = node.getContext("2d");
    if (context === null) return undefined;
    const ratio = window.devicePixelRatio || 1;
    const width = node.clientWidth;
    const height = node.clientHeight;
    node.width = width * ratio;
    node.height = height * ratio;
    context.scale(ratio, ratio);
    const style = getComputedStyle(node);
    const colors = CONFETTI_TOKENS.map((token) => style.getPropertyValue(token).trim()).filter((color) => color !== "");
    if (colors.length === 0) return undefined;
    const pieces: Piece[] = CANNONS.flatMap((cannon) => Array.from({ length: cannon.pieces }, (): Piece => {
      const angle = (cannon.angle + (Math.random() - 0.5) * 56) * Math.PI / 180;
      const speed = 9 + Math.random() * 11;
      return {
        x: width * cannon.x, y: height * 0.92, vx: Math.cos(angle) * speed, vy: Math.sin(angle) * speed,
        size: 5 + Math.random() * 5, spin: Math.random() * Math.PI, turn: (Math.random() - 0.5) * 0.4,
        color: colors[Math.floor(Math.random() * colors.length)]!, from: cannon.at,
      };
    }));
    const started = performance.now();
    let frame = 0;
    const draw = (time: number) => {
      const elapsed = time - started;
      context.clearRect(0, 0, width, height);
      if (elapsed >= CONFETTI_MS) return;
      const fade = Math.min(1, (CONFETTI_MS - elapsed) / 700);
      for (const piece of pieces) {
        if (elapsed < piece.from) continue;
        piece.vx *= DRAG;
        piece.vy = piece.vy * DRAG + GRAVITY;
        piece.x += piece.vx;
        piece.y += piece.vy;
        piece.spin += piece.turn;
        context.save();
        context.globalAlpha = fade;
        context.translate(piece.x, piece.y);
        context.rotate(piece.spin);
        context.fillStyle = piece.color;
        context.fillRect(-piece.size / 2, -piece.size / 4, piece.size, piece.size / 2);
        context.restore();
      }
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(frame);
      context.clearRect(0, 0, width, height);
    };
  }, [props.fire]);
  return <canvas ref={canvas} className="ln-confetti" aria-hidden="true" />;
}
