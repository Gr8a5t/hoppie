import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import mascot from "../../assets/mascot/mascot-512.webp";
import "./App.css";

function closeBubble() {
  return getCurrentWindow().close();
}

async function showDecodedImage(image: HTMLImageElement) {
  try {
    await image.decode();
    await invoke("image_decoded");
  } catch {
    // Release the hidden UI process so the next summon can retry.
    await closeBubble();
  }
}

export default function App() {
  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        void closeBubble();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  return (
    <img
      src={mascot}
      alt="Hoppie"
      width={112}
      height={112}
      draggable={false}
      onLoad={(event) => void showDecodedImage(event.currentTarget)}
      onError={() => void closeBubble()}
    />
  );
}
