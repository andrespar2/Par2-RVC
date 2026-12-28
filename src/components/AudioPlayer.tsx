import React, { useCallback, useEffect, useRef, useState } from "react";
import { Loader2, Pause, Play, VolumeX } from "lucide-react";
import { fileUrl, getWaveform } from "../api";
import { cn, formatDuration } from "../utils";

interface AudioPlayerProps {
  path: string | null | undefined;
  title?: string;
  peaks?: number[] | null;
  compact?: boolean;
  actions?: React.ReactNode;
  onEnded?: () => void;
}

function drawWave(canvas: HTMLCanvasElement, peaks: number[], progress: number) {
  const dpr = window.devicePixelRatio || 1;
  const width = canvas.clientWidth;
  const height = canvas.clientHeight;
  if (width <= 0 || height <= 0) return;
  if (canvas.width !== Math.round(width * dpr) || canvas.height !== Math.round(height * dpr)) {
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);
  const mid = height / 2;
  const barW = width < 240 ? 2 : 3;
  const gap = 1.4;
  const cols = Math.max(1, Math.floor(width / (barW + gap)));
  const gradient = ctx.createLinearGradient(0, 0, width, 0);
  gradient.addColorStop(0, "#8b6dff");
  gradient.addColorStop(0.6, "#5b8cff");
  gradient.addColorStop(1, "#22d3ee");
  const p = Math.max(0, Math.min(1, progress));
  for (let i = 0; i < cols; i++) {
    const from = Math.floor((i / cols) * peaks.length);
    const to = Math.max(from + 1, Math.floor(((i + 1) / cols) * peaks.length));
    let peak = 0;
    for (let j = from; j < to && j < peaks.length; j++) {
      if (peaks[j] > peak) peak = peaks[j];
    }
    const h = Math.max(2, Math.min(height - 2, peak * (height - 3)));
    const x = i * (barW + gap);
    const ratio = (i + 0.5) / cols;
    ctx.fillStyle = ratio <= p ? gradient : "rgba(95, 114, 150, 0.42)";
    const y = mid - h / 2;
    const r = Math.min(1.5, barW / 2);
    ctx.beginPath();
    ctx.roundRect(x, y, barW, h, r);
    ctx.fill();
  }
}

export function AudioPlayer({ path, title, peaks: peaksProp, compact = false, actions, onEnded }: AudioPlayerProps) {
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [peaks, setPeaks] = useState<number[]>(peaksProp ?? []);
  const [loading, setLoading] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [current, setCurrent] = useState(0);
  const [duration, setDuration] = useState(0);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setPlaying(false);
    setCurrent(0);
    setDuration(0);
    setError(null);
    if (peaksProp) {
      setPeaks(peaksProp);
      return;
    }
    setPeaks([]);
    if (!path) return;
    let alive = true;
    setLoading(true);
    getWaveform(path, 700)
      .then((wf) => {
        if (!alive) return;
        setPeaks(wf.peaks);
        if (wf.duration > 0) setDuration((d) => (d > 0 ? d : wf.duration));
      })
      .catch(() => {
        if (alive) setPeaks([]);
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [path, peaksProp]);

  const draw = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const safePeaks = peaks.length > 0 ? peaks : new Array(120).fill(0.05);
    drawWave(canvas, safePeaks, duration > 0 ? current / duration : 0);
  }, [peaks, current, duration]);

  useEffect(() => {
    draw();
  }, [draw]);

  useEffect(() => {
    const onResize = () => draw();
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [draw]);

  const toggle = async () => {
    const audio = audioRef.current;
    if (!audio || !path) return;
    setError(null);
    if (playing) {
      audio.pause();
      return;
    }
    try {
      await audio.play();
    } catch (e) {
      setError("No se pudo reproducir el audio. Comprueba que el archivo exista.");
      setPlaying(false);
    }
  };

  const seek = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const audio = audioRef.current;
    const canvas = canvasRef.current;
    if (!audio || !canvas || !Number.isFinite(audio.duration) || audio.duration <= 0) return;
    const rect = canvas.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    audio.currentTime = ratio * audio.duration;
    setCurrent(audio.currentTime);
  };

  if (!path) {
    return (
      <div className="audio-player">
        <div className="ap-btn" style={{ opacity: 0.4 }}>
          <VolumeX size={15} />
        </div>
        <div className="ap-main">
          <div className="ap-meta">
            <span className="ap-title">{title ?? "Sin audio"}</span>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className={cn("audio-player", compact && "compact")}>
      <audio
        ref={audioRef}
        src={fileUrl(path)}
        preload="metadata"
        onLoadedMetadata={(e) => {
          const d = e.currentTarget.duration;
          if (Number.isFinite(d)) setDuration(d);
        }}
        onDurationChange={(e) => {
          const d = e.currentTarget.duration;
          if (Number.isFinite(d)) setDuration(d);
        }}
        onTimeUpdate={(e) => setCurrent(e.currentTarget.currentTime)}
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => {
          setPlaying(false);
          setCurrent(0);
          onEnded?.();
        }}
        onError={() => {
          setError("No se pudo cargar el audio (archivo ausente o formato no soportado).");
          setPlaying(false);
        }}
      />
      <button type="button" className="ap-btn" onClick={() => void toggle()} title={playing ? "Pausar" : "Reproducir"} aria-label={playing ? "Pausar" : "Reproducir"}>
        {playing ? <Pause size={15} /> : <Play size={15} style={{ marginLeft: 1 }} />}
      </button>
      <div className="ap-main">
        {title && (
          <div className="ap-meta">
            <span className="ap-title">{title}</span>
          </div>
        )}
        <canvas ref={canvasRef} className="ap-wave" onClick={seek} title="Haz clic para buscar" />
        <div className="ap-meta">
          <span>
            {formatDuration(current)} / {formatDuration(duration)}
          </span>
          {loading && (
            <span className="row gap-4">
              <Loader2 size={11} className="spin" /> onda…
            </span>
          )}
        </div>
        {error && <div className="ap-error">{error}</div>}
      </div>
      {actions && <div className="ap-extra">{actions}</div>}
    </div>
  );
}
