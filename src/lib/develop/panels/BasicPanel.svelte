<script lang="ts">
  import Panel from "../../components/Panel.svelte";
  import Slider from "../../components/Slider.svelte";
  import { dev, preview, commit, autoTone, autoWhiteBalance, useJpegLook } from "../dev.svelte";
  import { ADJ_LABELS } from "../../edits";

  const e = $derived(dev.edits);
  const raw = $derived(dev.info?.isRaw ?? true);

  function fmt(key: string, v: number) {
    const s = key === "exposure" ? v.toFixed(2) : String(Math.round(v));
    return `${ADJ_LABELS[key] ?? key} ${v > 0 && key !== "temp" ? "+" : ""}${s}`;
  }
  const done = (key: string) => (v: number) => commit(fmt(key, v));

  function wbChanged() {
    dev.edits.wbMode = "custom";
    preview();
  }
  async function setWbMode(mode: string) {
    if (mode === "asShot") {
      dev.edits.wbMode = "asShot";
      dev.edits.temp = dev.asShot.temp;
      dev.edits.tint = dev.asShot.tint;
    } else if (mode === "auto") {
      autoWhiteBalance();
      dev.edits.wbMode = "auto";
    }
    preview();
    await commit(mode === "auto" ? "Weißabgleich: Automatisch" : "Weißabgleich: Wie Aufnahme");
  }
  async function auto() {
    autoTone();
    preview();
    await commit("Automatisch");
  }
  async function setBW(v: boolean) {
    dev.edits.bw = v;
    preview();
    await commit(v ? "Schwarzweiß" : "Farbe");
  }
  async function reset() {
    const d = dev.edits;
    for (const k of ["exposure", "contrast", "highlights", "shadows", "whites", "blacks", "texture", "clarity", "dehaze", "vibrance", "saturation"] as const)
      d[k] = 0;
    preview();
    await commit("Grundeinstellungen zurückgesetzt");
  }
</script>

<Panel title="Grundeinstellungen" id="basic" onreset={reset}>
  {#snippet actions()}
    <button class="ghost tiny" onclick={auto} title="Automatische Tonwerte">Auto</button>
  {/snippet}

  {#if raw}
    <div class="row treat">
      <span class="muted lab">Profil</span>
      <select value={e.profile?.kind ?? "standard"} disabled={!!dev.aiBusy} onchange={(ev) => {
        const v = (ev.target as HTMLSelectElement).value;
        if (v === "jpeg") useJpegLook();
        else { dev.edits.profile = { kind: "standard", key: dev.edits.profile?.key ?? "", amount: dev.edits.profile?.amount ?? 100 }; preview(); commit("Profil: Standard"); }
      }}>
        <option value="standard">Standard (neutral)</option>
        <option value="jpeg">Kamera-JPEG-Farben</option>
      </select>
    </div>
    {#if e.profile?.kind === "jpeg"}
      <Slider label="Profilstärke" bind:value={dev.edits.profile.amount} min={0} max={100} def={100} sign={false}
        oninput={preview} onchange={(v) => commit(`Profilstärke ${v}`)} />
    {/if}
  {/if}

  <div class="row treat">
    <span class="muted lab">Behandlung</span>
    <button class="ghost tiny" class:on={!e.bw} onclick={() => setBW(false)}>Farbe</button>
    <button class="ghost tiny" class:on={e.bw} onclick={() => setBW(true)}>Schwarzweiß</button>
  </div>

  <div class="row wb">
    <span class="muted lab">WA</span>
    {#if raw}
      <select value={e.wbMode} onchange={(ev) => setWbMode((ev.target as HTMLSelectElement).value)}>
        <option value="asShot">Wie Aufnahme</option>
        <option value="auto">Automatisch</option>
        <option value="custom" disabled>Benutzerdefiniert</option>
      </select>
    {:else}
      <span class="dim">Relativ (JPEG)</span>
    {/if}
  </div>
  {#if raw}
    <Slider label="Temperatur" bind:value={dev.edits.temp} min={2000} max={25000} step={50} log def={dev.asShot.temp}
      sign={false} gradient="linear-gradient(90deg,#5b74a8,#9e9e9e 40%,#c7a748)" oninput={wbChanged} onchange={done("temp")} />
    <Slider label="Tönung" bind:value={dev.edits.tint} min={-150} max={150} def={dev.asShot.tint}
      gradient="linear-gradient(90deg,#5d9a5a,#9e9e9e 50%,#a65a9a)" oninput={wbChanged} onchange={done("tint")} />
  {:else}
    <Slider label="Temperatur" bind:value={dev.edits.temp} min={-100} max={100}
      gradient="linear-gradient(90deg,#5b74a8,#9e9e9e 50%,#c7a748)" oninput={preview} onchange={done("temp")} />
    <Slider label="Tönung" bind:value={dev.edits.tint} min={-100} max={100}
      gradient="linear-gradient(90deg,#5d9a5a,#9e9e9e 50%,#a65a9a)" oninput={preview} onchange={done("tint")} />
  {/if}

  <div class="sub">Ton</div>
  <Slider label="Belichtung" bind:value={dev.edits.exposure} min={-5} max={5} step={0.01} decimals={2} oninput={preview} onchange={done("exposure")} />
  <Slider label="Kontrast" bind:value={dev.edits.contrast} min={-100} max={100} oninput={preview} onchange={done("contrast")} />
  <Slider label="Lichter" bind:value={dev.edits.highlights} min={-100} max={100} oninput={preview} onchange={done("highlights")} />
  <Slider label="Tiefen" bind:value={dev.edits.shadows} min={-100} max={100} oninput={preview} onchange={done("shadows")} />
  <Slider label="Weiß" bind:value={dev.edits.whites} min={-100} max={100} oninput={preview} onchange={done("whites")} />
  <Slider label="Schwarz" bind:value={dev.edits.blacks} min={-100} max={100} oninput={preview} onchange={done("blacks")} />

  <div class="sub">Präsenz</div>
  <Slider label="Struktur" bind:value={dev.edits.texture} min={-100} max={100} oninput={preview} onchange={done("texture")} />
  <Slider label="Klarheit" bind:value={dev.edits.clarity} min={-100} max={100} oninput={preview} onchange={done("clarity")} />
  <Slider label="Dunst entf." bind:value={dev.edits.dehaze} min={-100} max={100} oninput={preview} onchange={done("dehaze")} />
  <Slider label="Dynamik" bind:value={dev.edits.vibrance} min={-100} max={100} oninput={preview} onchange={done("vibrance")} />
  <Slider label="Sättigung" bind:value={dev.edits.saturation} min={-100} max={100} oninput={preview} onchange={done("saturation")} />
</Panel>

<style>
  .lab {
    width: 92px;
    flex: none;
  }
  .treat,
  .wb {
    height: 24px;
    gap: 2px;
  }
  .treat select,
  .wb select {
    flex: 1;
    padding: 1px 4px;
  }
  .sub {
    color: var(--dim);
    font-size: 10.5px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    margin: 8px 0 2px;
  }
  :global(.tiny) {
    padding: 1px 7px !important;
    font-size: 11px;
  }
</style>
