import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import mascot from "../../assets/mascot/mascot-512.webp";
import "./App.css";

function closeBubble() {
  return getCurrentWindow().close();
}

type BubbleState = "idle" | "listening" | "thinking" | "speaking";

export default function App() {
  const image = useRef<HTMLImageElement>(null);
  const [state, setState] = useState<BubbleState>("idle");
  const [revealed, setRevealed] = useState(false);
  const [pageVisible, setPageVisible] = useState(() => !document.hidden);

  useEffect(() => {
    const mascotImage = image.current;
    if (!mascotImage) return;

    let active = true;
    const subscription = listen<BubbleState>("hoppie://state", ({ payload }) => {
      if (active) setState(payload);
    });

    async function reveal(mascotImage: HTMLImageElement) {
      try {
        await Promise.all([mascotImage.decode(), subscription]);
        if (!active) return;
        await invoke("image_decoded");
        if (active) setRevealed(true);
      } catch {
        // Release the hidden UI process so the next summon can retry.
        if (active) await closeBubble();
      }
    }

    function onVisibilityChange() {
      setPageVisible(!document.hidden);
    }

    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        void closeBubble();
      }
    }
    document.addEventListener("visibilitychange", onVisibilityChange);
    window.addEventListener("keydown", onKeyDown);
    onVisibilityChange();
    void reveal(mascotImage);

    return () => {
      active = false;
      document.removeEventListener("visibilitychange", onVisibilityChange);
      window.removeEventListener("keydown", onKeyDown);
      void subscription.then((unlisten) => unlisten(), () => {});
    };
  }, []);

  return (
    <div className="bubble" data-state={state} data-animating={revealed && pageVisible}>
      <div className="bubble-ring" aria-hidden="true" />
      <img
        ref={image}
        className="bubble-mascot"
        src={mascot}
        alt="Hoppie"
        width={112}
        height={112}
        draggable={false}
      />
    </div>
  );
}
