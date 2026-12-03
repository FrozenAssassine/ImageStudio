<script lang="ts">
  import { onMount } from "svelte";
  import { previewUrl, thumbUrl, type PhotoRow } from "../api";
  import { app, photoById, rotateSelected } from "../state.svelte";

  let { visible }: { visible: PhotoRow[] } = $props();

  const photo = $derived(photoById(app.currentId));
  let loadedFor = $state<number | null>(null);

  let container: HTMLDivElement;
  let cw = $state(800);
  let ch = $state(600);
  let imgW = $state(2560);
  let imgH = $state(1707);

  type ZoomMode = "fit" | "100" | "200" | "custom";
  let zoomMode = $state<ZoomMode>("fit");
  let customScale = $state(1);
  let pan = $state({ x: 0, y: 0 });
  let lockZoom = $state(true); // Keep zoom when moving between photos to compare focus

  const fitScale = $derived.by(() => {
    if (!cw || !ch || !imgW || !imgH) return 1;
    const pad = 32;
    return Math.min((cw - pad) / imgW, (ch - pad) / imgH);
  });

  const scale = $derived.by(() => {
    switch (zoomMode) {
      case "fit":
        return fitScale;
      case "100":
        return 1;
      case "200":
        return 2;
      case "custom":
        return customScale;
    }
  });

  const isZoomed = $derived(scale > fitScale * 1.02);

  // ResizeObserver for viewport dimensions
  onMount(() => {
    if (!container) return;
    const ro = new ResizeObserver((entries) => {
      for (const e of entries) {
        cw = e.contentRect.width;
        ch = e.contentRect.height;
      }
      clampPan();
    });
    ro.observe(container);
    return () => ro.disconnect();
  });

  // Reset zoom on photo change if lockZoom is false
  let lastPhotoId = $state<number | null>(null);
  $effect(() => {
    if (photo && photo.id !== lastPhotoId) {
      lastPhotoId = photo.id;
      if (!lockZoom) {
        zoomMode = "fit";
        pan = { x: 0, y: 0 };
      } else {
        clampPan();
      }
    }
  });

  function clampPan() {
    if (!isZoomed) {
      pan = { x: 0, y: 0 };
      return;
    }
    const maxPanX = Math.max(0, (imgW * scale - (cw - 32)) / 2);
    const maxPanY = Math.max(0, (imgH * scale - (ch - 32)) / 2);
    pan = {
      x: Math.max(-maxPanX, Math.min(maxPanX, pan.x)),
      y: Math.max(-maxPanY, Math.min(maxPanY, pan.y)),
    };
  }

  function setZoom(mode: ZoomMode, targetScale?: number) {
    zoomMode = mode;
    if (mode === "custom" && targetScale) {
      customScale = targetScale;
    }
    if (mode === "fit") {
      pan = { x: 0, y: 0 };
    } else {
      clampPan();
    }
  }

  function toggleZoomAt(clientX: number, clientY: number) {
    if (isZoomed) {
      setZoom("fit");
    } else {
      // Zoom into clicked point at 100%
      const rect = container.getBoundingClientRect();
      const clickX = clientX - rect.left - cw / 2;
      const clickY = clientY - rect.top - ch / 2;

      const newScale = 1.0;
      zoomMode = "100";
      pan = {
        x: -clickX * (newScale / fitScale - 1),
        y: -clickY * (newScale / fitScale - 1),
      };
      clampPan();
    }
  }

  // Pointer dragging to pan
  let isDown = $state(false);
  let didDrag = $state(false);
  let startPos = { x: 0, y: 0 };
  let startPan = { x: 0, y: 0 };

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest(".hud")) return;
    isDown = true;
    didDrag = false;
    startPos = { x: e.clientX, y: e.clientY };
    startPan = { ...pan };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    if (!isDown) return;
    const dx = e.clientX - startPos.x;
    const dy = e.clientY - startPos.y;
    if (Math.hypot(dx, dy) > 4) {
      didDrag = true;
    }
    if (isZoomed && didDrag) {
      pan = {
        x: startPan.x + dx,
        y: startPan.y + dy,
      };
      clampPan();
    }
  }

  function onPointerUp(e: PointerEvent) {
    if (!isDown) return;
    isDown = false;
    if ((e.target as HTMLElement).closest(".hud")) return;
    if (!didDrag) {
      toggleZoomAt(e.clientX, e.clientY);
    }
  }

  function onWheel(e: WheelEvent) {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.2 : 1 / 1.2;
    const rect = container.getBoundingClientRect();
    const cursorX = e.clientX - rect.left - cw / 2;
    const cursorY = e.clientY - rect.top - ch / 2;

    const oldScale = scale;
    const newScale = Math.max(fitScale * 0.5, Math.min(fitScale * 12, oldScale * factor));

    if (Math.abs(newScale - fitScale) < 0.05 && factor < 1) {
      setZoom("fit");
      return;
    }

    zoomMode = "custom";
    customScale = newScale;

    // Zoom towards cursor position
    const ratio = newScale / oldScale;
    pan = {
      x: cursorX - (cursorX - pan.x) * ratio,
      y: cursorY - (cursorY - pan.y) * ratio,
    };
    clampPan();
  }

  function stepZoom(direction: 1 | -1) {
    const factor = direction > 0 ? 1.3 : 1 / 1.3;
    const newScale = Math.max(fitScale * 0.5, Math.min(fitScale * 12, scale * factor));
    if (direction < 0 && newScale <= fitScale * 1.05) {
      setZoom("fit");
    } else {
      setZoom("custom", newScale);
    }
  }

  // Pre-fetch neighbours' previews so arrow-key culling is instant
  const cache = new Map<number, HTMLImageElement>();
  $effect(() => {
    const id = app.currentId;
    if (id == null) return;
    const i = visible.findIndex((p) => p.id === id);
    const want = [i + 1, i + 2, i + 3, i - 1].filter((k) => k >= 0 && k < visible.length).map((k) => visible[k]);
    for (const p of want) {
      if (!cache.has(p.id) && p.thumbReady) {
        const img = new Image();
        img.decoding = "async";
        img.src = previewUrl(p);
        img.decode?.().catch(() => {});
        cache.set(p.id, img);
      }
    }
    if (cache.size > 20) {
      for (const k of [...cache.keys()].slice(0, cache.size - 20)) cache.delete(k);
    }
  });

  const zoomPercent = $derived(
    zoomMode === "fit" ? "Fit" : `${Math.round((scale / fitScale) * 100)}%`
  );
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="loupe"
  bind:this={container}
  onwheel={onWheel}
  onpointerdown={onPointerDown}
  onpointermove={onPointerMove}
  onpointerup={onPointerUp}
  class:zoomed={isZoomed}
  class:dragging={isDown && didDrag}
>
  {#if photo}
    <div
      class="img-container"
      style:width="{imgW}px"
      style:height="{imgH}px"
      style:transform="translate(calc(-50% + {pan.x}px), calc(-50% + {pan.y}px)) scale({scale})"
    >
      <img
        class="low"
        src={thumbUrl(photo)}
        alt=""
        draggable="false"
        class:hidden={loadedFor === photo.id}
      />
      {#key `${photo.id}-${photo.thumbV}`}
        <img
          class="full"
          src={previewUrl(photo)}
          alt=""
          draggable="false"
          onload={(e) => {
            loadedFor = photo.id;
            const t = e.currentTarget as HTMLImageElement;
            if (t.naturalWidth && t.naturalHeight) {
              imgW = t.naturalWidth;
              imgH = t.naturalHeight;
              clampPan();
            }
          }}
        />
      {/key}
    </div>

    <!-- Top info HUD -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      class="hud top-hud"
      onpointerdown={(e) => e.stopPropagation()}
      onpointerup={(e) => e.stopPropagation()}
      onclick={(e) => e.stopPropagation()}
    >
      <span class="filename">{photo.filename}</span>
      {#if photo.flag === 1}<span class="tag">⚑ Pick</span>{/if}
      {#if photo.flag === -1}<span class="tag rej">✕ Abgelehnt</span>{/if}
      {#if photo.rating}<span>{"★".repeat(photo.rating)}</span>{/if}
      {#if photo.width && photo.height}
        <span class="dim">{photo.width} × {photo.height}</span>
      {/if}
    </div>

    <!-- Bottom Zoom & Action HUD -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      class="hud bottom-hud"
      onpointerdown={(e) => e.stopPropagation()}
      onpointerup={(e) => e.stopPropagation()}
      onclick={(e) => e.stopPropagation()}
    >
      <div class="hud-group">
        <button
          class="hud-btn"
          class:on={zoomMode === "fit"}
          title="Gesamtes Bild einpassen (Taste 0)"
          onclick={() => setZoom("fit")}
        >
          Einpassen
        </button>
        <button
          class="hud-btn"
          class:on={zoomMode === "100"}
          title="1:1 Pixelansicht zur Schärfebeurteilung (Taste Z)"
          onclick={() => setZoom("100")}
        >
          100%
        </button>
        <button
          class="hud-btn"
          class:on={zoomMode === "200"}
          title="200% Vergrößerung"
          onclick={() => setZoom("200")}
        >
          200%
        </button>
      </div>

      <div class="hud-group">
        <button class="hud-btn icon-btn" title="Verkleinern (-)" onclick={() => stepZoom(-1)}>−</button>
        <span class="zoom-text" title="Aktueller Zoom">{zoomPercent}</span>
        <button class="hud-btn icon-btn" title="Vergrößern (+)" onclick={() => stepZoom(1)}>+</button>
      </div>

      <div class="hud-sep"></div>

      <!-- Quick Rotation Buttons -->
      <div class="hud-group">
        <button
          class="hud-btn icon-btn"
          title="90° gegen den Uhrzeigersinn drehen (Taste [)"
          onclick={() => rotateSelected(false)}
        >
          ⤾
        </button>
        <button
          class="hud-btn icon-btn"
          title="90° im Uhrzeigersinn drehen (Taste ])"
          onclick={() => rotateSelected(true)}
        >
          ⤿
        </button>
      </div>

      <div class="hud-sep"></div>

      <!-- Lock Zoom toggle -->
      <label class="lock-label" title="Zoomstufe beim Weiterblättern mit Pfeiltasten beibehalten (optimal für Fokusvergleich)">
        <input type="checkbox" bind:checked={lockZoom} />
        <span>Fokus-Lock</span>
      </label>
    </div>
  {/if}
</div>

<style>
  .loupe {
    position: absolute;
    inset: 0;
    background: var(--bg);
    overflow: hidden;
    cursor: zoom-in;
    user-select: none;
    touch-action: none;
  }
  .loupe.zoomed {
    cursor: grab;
  }
  .loupe.dragging {
    cursor: grabbing;
  }

  .img-container {
    position: absolute;
    left: 50%;
    top: 50%;
    transform-origin: center center;
    pointer-events: none;
    will-change: transform;
  }

  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
    image-rendering: auto;
  }

  .low.hidden {
    visibility: hidden;
  }

  .hud {
    position: absolute;
    display: flex;
    align-items: center;
    gap: 8px;
    background: rgba(22, 22, 24, 0.82);
    backdrop-filter: blur(8px);
    border: 1px solid rgba(255, 255, 255, 0.08);
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.4);
    border-radius: 6px;
    color: var(--text-2);
    font-size: 12px;
    z-index: 10;
    cursor: default;
    pointer-events: auto;
  }

  .top-hud {
    left: 14px;
    top: 12px;
    padding: 5px 12px;
  }

  .bottom-hud {
    left: 50%;
    bottom: 16px;
    transform: translateX(-50%);
    padding: 4px 8px;
    gap: 8px;
  }

  .hud-group {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .hud-sep {
    width: 1px;
    height: 16px;
    background: rgba(255, 255, 255, 0.12);
  }

  .hud-btn {
    padding: 3px 8px;
    background: transparent;
    border: none;
    border-radius: 4px;
    color: var(--text-2);
    font-size: 11.5px;
    cursor: pointer;
    transition: background 0.12s, color 0.12s;
  }
  .hud-btn:hover {
    background: rgba(255, 255, 255, 0.1);
    color: var(--text);
  }
  .hud-btn.on {
    background: var(--hi);
    color: #fff;
    font-weight: 500;
  }
  .icon-btn {
    padding: 3px 7px;
    font-size: 13px;
  }

  .zoom-text {
    font-size: 11.5px;
    color: var(--text);
    min-width: 42px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }

  .lock-label {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    color: var(--text-2);
    cursor: pointer;
    padding: 2px 4px;
  }
  .lock-label input {
    cursor: pointer;
    accent-color: var(--hi);
    margin: 0;
  }

  .filename {
    font-weight: 500;
    color: var(--text);
  }
  .dim {
    color: var(--text-3);
    font-size: 11px;
  }
  .tag {
    color: var(--hi);
  }
  .tag.rej {
    color: var(--danger);
  }
</style>
