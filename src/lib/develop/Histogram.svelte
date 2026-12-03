<script lang="ts">
  import { dev } from "./dev.svelte";
  import { photoById, app } from "../state.svelte";

  const W = 256, H = 90;

  const paths = $derived.by(() => {
    const h = dev.histogram;
    if (!h) return null;
    let max = 1;
    for (const ch of [h.r, h.g, h.b]) for (let i = 1; i < 255; i++) max = Math.max(max, ch[i]);
    const mk = (a: Uint32Array) => {
      let d = `M0 ${H}`;
      for (let i = 0; i < 256; i++) d += `L${i} ${(H - Math.min(1, Math.sqrt(a[i] / max)) * (H - 2)).toFixed(1)}`;
      return d + `L${W} ${H}Z`;
    };
    const total = h.l.reduce((a, b) => a + b, 0) || 1;
    return { r: mk(h.r), g: mk(h.g), b: mk(h.b), clipLo: h.l[0] / total > 0.005, clipHi: (h.r[255] + h.g[255] + h.b[255]) / total > 0.005 };
  });
  const photo = $derived(photoById(app.currentId));
</script>

<div class="hist">
  <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none">
    {#if paths}
      <g style="mix-blend-mode: screen">
        <path d={paths.r} fill="rgba(200,80,80,0.55)" />
        <path d={paths.g} fill="rgba(80,180,90,0.55)" />
        <path d={paths.b} fill="rgba(80,110,210,0.55)" />
      </g>
    {/if}
  </svg>
  {#if paths?.clipLo}<span class="clip lo" title="Tiefen beschnitten"></span>{/if}
  {#if paths?.clipHi}<span class="clip hi" title="Lichter beschnitten"></span>{/if}
  {#if photo}
    <div class="exif">
      <span>ISO {photo.iso ?? "–"}</span>
      <span>{photo.focal ? Math.round(photo.focal) + " mm" : "–"}</span>
      <span>f/{photo.aperture?.toFixed(1) ?? "–"}</span>
      <span>{photo.shutter ?? "–"}</span>
    </div>
    {#if photo.filmSim}<div class="film" title="Filmsimulation der Kamera">{photo.filmSim}</div>{/if}
  {/if}
</div>

<style>
  .hist {
    position: relative;
    padding: 8px 10px 6px;
    border-bottom: 1px solid var(--line);
  }
  svg {
    width: 100%;
    height: 90px;
    display: block;
    background: #19191a;
  }
  .clip {
    position: absolute;
    top: 11px;
    width: 7px;
    height: 7px;
    background: #ddd;
  }
  .clip.lo {
    left: 13px;
  }
  .clip.hi {
    right: 13px;
  }
  .exif {
    display: flex;
    justify-content: space-between;
    color: var(--text-2);
    font-size: 11px;
    margin-top: 5px;
  }
  .film {
    text-align: center;
    color: var(--dim);
    font-size: 10.5px;
  }
</style>
