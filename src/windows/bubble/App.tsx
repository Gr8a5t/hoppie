import { useEffect, useRef, useState, type PointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import mascot from "../../assets/mascot/mascot-512.webp";
import "./App.css";

function closeBubble() {
  return getCurrentWindow().close();
}

type BubbleState = "idle" | "listening" | "thinking" | "speaking" | "error";
type BubbleMode = "normal" | "move";
const IDLE_HOP_INTERVAL_MS = 10_000;

export default function App() {
  const image = useRef<HTMLImageElement>(null);
  const [state, setState] = useState<BubbleState>("idle");
  const [mode, setMode] = useState<BubbleMode>("normal");
  const [revealed, setRevealed] = useState(false);
  const [motionAllowed, setMotionAllowed] = useState(false);
  const [movingState, setMovingState] = useState<BubbleState | null>(null);
  const canAnimate = revealed && motionAllowed && mode === "normal" && state !== "error";

  useEffect(() => {
    const mascotImage = image.current;
    if (!mascotImage) return;

    let active = true;
    const subscriptions = [
      listen<BubbleState>("hoppie://state", ({ payload }) => {
        if (active) setState(payload);
      }),
      listen<BubbleMode>("hoppie://mode", ({ payload }) => {
        if (active) setMode(payload);
      }),
    ];

    async function reveal(mascotImage: HTMLImageElement) {
      try {
        await Promise.all([mascotImage.decode(), ...subscriptions]);
        if (!active) return;
        await invoke("image_decoded");
        if (active) setRevealed(true);
      } catch {
        // Release the hidden UI process so the next summon can retry.
        if (active) await closeBubble();
      }
    }

    const motionPreference = window.matchMedia("(prefers-reduced-motion: reduce)");
    function updateMotionAllowed() {
      setMotionAllowed(!document.hidden && !motionPreference.matches);
    }

    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        void invoke("escape_bubble");
      }
    }
    document.addEventListener("visibilitychange", updateMotionAllowed);
    motionPreference.addEventListener("change", updateMotionAllowed);
    window.addEventListener("keydown", onKeyDown);
    updateMotionAllowed();
    void reveal(mascotImage);

    return () => {
      active = false;
      document.removeEventListener("visibilitychange", updateMotionAllowed);
      motionPreference.removeEventListener("change", updateMotionAllowed);
      window.removeEventListener("keydown", onKeyDown);
      for (const subscription of subscriptions) {
        void subscription.then((unlisten) => unlisten(), () => {});
      }
    };
  }, []);

  useEffect(() => {
    if (!canAnimate) {
      setMovingState(null);
      return;
    }

    if (state !== "idle") {
      setMovingState(state);
      return;
    }

    setMovingState(null);
    let timer = window.setTimeout(hop, IDLE_HOP_INTERVAL_MS);
    function hop() {
      if (!document.hidden) setMovingState("idle");
      timer = window.setTimeout(hop, IDLE_HOP_INTERVAL_MS);
    }
    return () => window.clearTimeout(timer);
  }, [canAnimate, state]);

  async function startDrag(event: PointerEvent<HTMLImageElement>) {
    if (mode !== "move" || event.button !== 0) return;
    event.preventDefault();
    try {
      if (await invoke<boolean>("begin_bubble_drag")) {
        await getCurrentWindow().startDragging();
      }
    } catch (error) {
      console.warn("Could not start dragging Hoppie", error);
    }
  }

  return (
    <div
      className={canAnimate && movingState === state ? "bubble is-moving" : "bubble"}
      data-state={state}
      data-mode={mode}
      onAnimationEnd={() => setMovingState(null)}
    >
      <div className="bubble-ring" aria-hidden="true" />
      <img
        ref={image}
        className="bubble-mascot"
        src={mascot}
        alt="Hoppie"
        width={112}
        height={112}
        draggable={false}
        onPointerDown={startDrag}
      />
    </div>
  );
}
