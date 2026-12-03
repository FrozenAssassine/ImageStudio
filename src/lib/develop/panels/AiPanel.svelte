<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import Panel from "../../components/Panel.svelte";
  import Slider from "../../components/Slider.svelte";
  import { dev, preview, commit, runDenoise, applyRetouch, chooseSky, getRenderer } from "../dev.svelte";

  let strength = $state(1.2);
  const busy = $derived(!!dev.aiBusy);

  async function pickSky() {
    const f = await open({
      title: "Himmelbild wählen",
      filters: [{ name: "Bilder", extensions: ["jpg", "jpeg", "png", "tif", "tiff", "webp"] }],
    });
    if (f && !Array.isArray(f)) chooseSky(f);
  }
  function removeSky() {
    dev.edits.sky = null;
    getRenderer()?.setSkyImage("", null);
    preview();
    commit("Himmel entfernt");
  }
  function removeDenoise() {
    dev.edits.aiDenoise = null;
    commit("KI-Rauschentfernung entfernt");
  }
  function removeRetouch(i: number) {
    dev.edits.retouch.splice(i, 1);
    commit("Retusche entfernt");
  }
  const skyDone = (k: string) => () => commit(`Himmel: ${k}`);
</script>

<Panel title="KI-Werkzeuge" id="ai">
  {#snippet actions()}
    <button class="ghost tiny" title="KI-Modelle verwalten" onclick={() => (dev.modelsOpen = true)}>Modelle</button>
  {/snippet}

  <!-- Denoise -->
  <div class="sec">
    <div class="sub">Rauschentfernung</div>
    {#if dev.edits.aiDenoise}
      <Slider label="Betrag" bind:value={dev.edits.aiDenoise.amount} min={0} max={100} def={100} sign={false}
        onchange={(v) => commit(`KI-Rauschentfernung ${v}`)} />
      <div class="row btns">
        <button class="ghost tiny" disabled={busy} onclick={() => runDenoise(strength)}>Neu berechnen</button>
        <button class="ghost tiny" onclick={removeDenoise}>Entfernen</button>
      </div>
    {/if}
    <Slider label="Stärke" bind:value={strength} min={0.3} max={4} step={0.1} decimals={1} def={1.2} sign={false} />
    {#if !dev.edits.aiDenoise}
      <button class="full" disabled={busy} onclick={() => runDenoise(strength)}>Rauschen entfernen</button>
      <div class="dim hint">Berechnet das Bild in voller Auflösung auf der GPU neu (ca. 20–40 s). Bleibt nicht-destruktiv.</div>
    {/if}
  </div>

  <!-- Remove / generative fill -->
  <div class="sec">
    <div class="sub">Entfernen &amp; Generatives Füllen <span class="kbd">Q</span></div>
    <button class="full" class:on={dev.tool === "retouch"} onclick={() => (dev.tool = dev.tool === "retouch" ? "none" : "retouch")}>
      {dev.tool === "retouch" ? "Pinsel aktiv – Bereich übermalen" : "Bereich übermalen…"}
    </button>
    {#if dev.tool === "retouch"}
      <Slider label="Größe" value={Math.round(dev.brush.size * 1000)} min={3} max={300} def={40} sign={false}
        oninput={(v) => (dev.brush.size = v / 1000)} />
      <Slider label="Stärke" value={Math.round(dev.retouchStrength * 100)} min={5} max={100} def={100} sign={false}
        oninput={(v) => (dev.retouchStrength = v / 100)} />
      <input class="prompt" placeholder="Was soll entstehen? Englisch (leer = entfernen)" bind:value={dev.retouchPrompt}
        onkeydown={(e) => { e.stopPropagation(); if (e.key === "Enter") applyRetouch(); }} />
      <div class="row btns">
        <button class="tiny primary" disabled={busy || !dev.retouchStrokes.length} onclick={applyRetouch}>
          {dev.retouchPrompt.trim() ? "Generieren" : "Entfernen"}
        </button>
        <button class="ghost tiny" disabled={!dev.retouchStrokes.length} onclick={() => (dev.retouchStrokes = [])}>Verwerfen</button>
      </div>
      <div class="dim hint">Leer: LaMa entfernt das Objekt (schnell). Mit Text (auf Englisch): Stable Diffusion erzeugt neuen Inhalt. Stärke 30–50 % verändert nur sanft, höher ersetzt den Bereich (~20–30 s).</div>
    {/if}
    {#each dev.edits.retouch as r, i (r.id)}
      <div class="item">
        <span>{r.kind === "generate" ? "✦" : r.kind === "clone" ? "⎘" : "✚"}</span>
        <span class="name" title={r.prompt}>{r.kind === "generate" ? r.prompt : r.kind === "clone" ? "Kopierstempel" : r.kind === "fill" ? "Fläche füllen" : "Entfernen"} {i + 1}</span>
        <button class="ghost x" title="Löschen" onclick={() => removeRetouch(i)}>✕</button>
      </div>
    {/each}
  </div>

  <!-- Sky replacement -->
  <div class="sec">
    <div class="sub">Himmel ersetzen</div>
    {#if dev.edits.sky}
      <div class="row path" title={dev.edits.sky.path}>{dev.edits.sky.path.split(/[\\/]/).pop()}</div>
      <Slider label="Betrag" bind:value={dev.edits.sky.amount} min={0} max={100} def={100} sign={false} oninput={preview} onchange={skyDone("Betrag")} />
      <Slider label="Skalierung" bind:value={dev.edits.sky.scale} min={50} max={300} def={100} sign={false} suffix="%" oninput={preview} onchange={skyDone("Skalierung")} />
      <Slider label="Versatz X" bind:value={dev.edits.sky.offsetX} min={-100} max={100} oninput={preview} onchange={skyDone("Versatz")} />
      <Slider label="Versatz Y" bind:value={dev.edits.sky.offsetY} min={-100} max={100} oninput={preview} onchange={skyDone("Versatz")} />
      <Slider label="Belichtung" bind:value={dev.edits.sky.exposure} min={-3} max={3} step={0.05} decimals={2} oninput={preview} onchange={skyDone("Belichtung")} />
      <Slider label="Temperatur" bind:value={dev.edits.sky.temp} min={-100} max={100} gradient="linear-gradient(90deg,#5b74a8,#9e9e9e 50%,#c7a748)" oninput={preview} onchange={skyDone("Temperatur")} />
      <Slider label="Kante" bind:value={dev.edits.sky.edge} min={0} max={100} def={20} sign={false} oninput={preview} onchange={skyDone("Kante")} />
      <div class="row btns">
        <button class="ghost tiny" disabled={busy} onclick={pickSky}>Anderes Bild…</button>
        <button class="ghost tiny" onclick={removeSky}>Entfernen</button>
      </div>
    {:else}
      <button class="full" disabled={busy} onclick={pickSky}>Himmelbild wählen…</button>
      <div class="dim hint">Der Himmel wird per KI erkannt und durch dein Bild ersetzt; Helligkeit wird automatisch angeglichen.</div>
    {/if}
  </div>
</Panel>

<style>
  .sec {
    padding: 2px 0 8px;
  }
  .sec + .sec {
    border-top: 1px solid var(--line);
    padding-top: 6px;
  }
  .sub {
    color: var(--dim);
    font-size: 10.5px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    margin: 2px 0 4px;
  }
  .full {
    width: 100%;
  }
  .btns {
    gap: 4px;
    margin: 4px 0;
  }
  .hint {
    font-size: 10.5px;
    margin-top: 4px;
  }
  .prompt {
    width: 100%;
    margin: 4px 0;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 4px;
    color: var(--text-2);
  }
  .item .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .x {
    padding: 0 4px;
    color: var(--dim);
  }
  .path {
    color: var(--text-2);
    font-size: 11px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    margin-bottom: 2px;
  }
</style>
