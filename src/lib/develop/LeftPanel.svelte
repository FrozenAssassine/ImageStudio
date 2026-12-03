<script lang="ts">
  import Panel from "../components/Panel.svelte";
  import { dev, gotoHistory, clearHistory, applyPreset, copySettings, pasteSettings, resetAll } from "./dev.svelte";
  import { app, toast } from "../state.svelte";
  import { api, thumbUrl } from "../api";
  import { photoById } from "../state.svelte";
  import { ask } from "@tauri-apps/plugin-dialog";
  import { stripAiMasks } from "../edits";

  const groups = $derived.by(() => {
    const m = new Map<string, typeof app.presets>();
    for (const p of app.presets) {
      if (!m.has(p.group)) m.set(p.group, []);
      m.get(p.group)!.push(p);
    }
    return [...m.entries()];
  });

  let saving = $state(false);
  let name = $state("");
  let group = $state("Benutzer");
  const SECTIONS = [
    { id: "wb", label: "Weißabgleich", keys: ["wbMode", "temp", "tint"] },
    { id: "tone", label: "Ton", keys: ["exposure", "contrast", "highlights", "shadows", "whites", "blacks"] },
    { id: "presence", label: "Präsenz", keys: ["texture", "clarity", "dehaze", "vibrance", "saturation", "bw"] },
    { id: "curve", label: "Gradationskurve", keys: ["curve"] },
    { id: "hsl", label: "Farbmischer", keys: ["hsl"] },
    { id: "grading", label: "Color Grading", keys: ["grading"] },
    { id: "detail", label: "Details", keys: ["sharpen", "sharpenRadius", "sharpenDetail", "sharpenMasking", "nrLuma", "nrColor"] },
    { id: "effects", label: "Effekte", keys: ["vignette", "vigMidpoint", "vigRoundness", "vigFeather", "grain", "grainSize", "grainRough"] },
    { id: "masks", label: "Masken", keys: ["masks"] },
    { id: "crop", label: "Freistellen", keys: ["crop"] },
  ];
  let include = $state<Record<string, boolean>>({
    wb: false, tone: true, presence: true, curve: true, hsl: true, grading: true, detail: true, effects: true, masks: false, crop: false,
  });

  async function savePreset() {
    if (!name.trim()) return;
    const snap = $state.snapshot(dev.edits) as any;
    const out: any = {};
    for (const s of SECTIONS) if (include[s.id]) for (const k of s.keys) out[k] = snap[k];
    if (out.masks) out.masks = stripAiMasks(out.masks);
    if (include.wb) out.__raw = dev.info?.isRaw ?? true;
    await api.presetSave(name.trim(), group.trim() || "Benutzer", JSON.stringify(out));
    app.presets = await api.presetsList();
    saving = false;
    toast(`Vorgabe „${name.trim()}" gespeichert`);
    name = "";
  }
  async function del(id: number, n: string) {
    if (!(await ask(`Vorgabe „${n}" löschen?`, { title: "Vorgabe löschen", kind: "warning" }))) return;
    await api.presetDelete(id);
    app.presets = await api.presetsList();
  }
  let openGroups = $state<Record<string, boolean>>({});

  const photo = $derived(photoById(dev.photoId));
</script>

<div class="left scroll">
  {#if photo}
    <div class="nav">
      <img src={thumbUrl(photo)} alt="" draggable="false" />
    </div>
  {/if}

  <Panel title="Vorgaben" id="presets">
    {#snippet actions()}
      <button class="ghost tiny" title="Neue Vorgabe aus aktuellen Einstellungen" onclick={() => (saving = !saving)}>＋</button>
    {/snippet}
    {#if saving}
      <div class="save">
        <input placeholder="Name" bind:value={name} onkeydown={(e) => { e.stopPropagation(); if (e.key === "Enter") savePreset(); }} />
        <input placeholder="Gruppe" bind:value={group} onkeydown={(e) => e.stopPropagation()} />
        <div class="checks">
          {#each SECTIONS as s}
            <label><input type="checkbox" bind:checked={include[s.id]} /> {s.label}</label>
          {/each}
        </div>
        <div class="row">
          <span class="grow"></span>
          <button class="ghost tiny" onclick={() => (saving = false)}>Abbrechen</button>
          <button class="tiny" disabled={!name.trim()} onclick={savePreset}>Speichern</button>
        </div>
      </div>
    {/if}
    {#each groups as [g, list]}
      <button class="grp" onclick={() => (openGroups[g] = !(openGroups[g] ?? true))}>
        <span class="caret" class:open={openGroups[g] ?? true}>▸</span> {g}
      </button>
      {#if openGroups[g] ?? true}
        {#each list as p (p.id)}
          <div class="preset">
            <button class="ghost name" onclick={() => applyPreset(p.edits, p.name)}>{p.name}</button>
            <button class="ghost x" title="Löschen" onclick={() => del(p.id, p.name)}>✕</button>
          </div>
        {/each}
      {/if}
    {:else}
      <div class="dim small">Noch keine Vorgaben. Mit ＋ die aktuellen Einstellungen speichern.</div>
    {/each}
  </Panel>

  <Panel title="Protokoll" id="history">
    {#snippet actions()}
      <button class="ghost tiny" title="Protokoll löschen" onclick={clearHistory}>Löschen</button>
    {/snippet}
    <div class="hist">
      {#each [...dev.history.keys()].reverse() as i}
        <button class="ghost item" class:on={i === dev.histPos} onclick={() => gotoHistory(i)}>
          <span>{dev.history[i].label}</span>
        </button>
      {/each}
      <button class="ghost item" class:on={dev.histPos === -1} onclick={() => gotoHistory(-1)}>Original</button>
    </div>
  </Panel>
</div>

<div class="bottom">
  <button onclick={copySettings} title="Strg+C">Kopieren</button>
  <button disabled={!app.clipboard} onclick={() => dev.photoId != null && pasteSettings([dev.photoId])} title="Strg+V">Einfügen</button>
  <span class="grow"></span>
  <button class="ghost" onclick={resetAll} title="Alle Einstellungen zurücksetzen">Zurücksetzen</button>
</div>

<style>
  .left {
    flex: 1;
  }
  .nav {
    padding: 10px;
    display: flex;
    justify-content: center;
    border-bottom: 1px solid var(--line);
    background: var(--bg-2);
  }
  .nav img {
    max-width: 100%;
    max-height: 150px;
    object-fit: contain;
  }
  .grp {
    display: block;
    width: 100%;
    text-align: left;
    background: transparent;
    padding: 3px 0;
    color: var(--text-2);
  }
  .caret {
    display: inline-block;
    font-size: 9px;
    color: var(--dim);
    transition: transform 0.1s;
  }
  .caret.open {
    transform: rotate(90deg);
  }
  .preset {
    display: flex;
    align-items: center;
  }
  .preset .name {
    flex: 1;
    text-align: left;
    padding-left: 16px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .x {
    visibility: hidden;
    padding: 0 5px;
    color: var(--dim);
  }
  .preset:hover .x {
    visibility: visible;
  }
  .save {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 6px;
    margin-bottom: 8px;
    background: var(--bg-2);
    border-radius: 3px;
  }
  .checks {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 2px 6px;
    font-size: 11px;
  }
  .checks label {
    display: flex;
    align-items: center;
  }
  .hist {
    display: flex;
    flex-direction: column;
    max-height: 340px;
    overflow-y: auto;
  }
  .item {
    text-align: left;
    padding: 2px 6px;
    color: var(--text-2);
    border-radius: 2px;
  }
  .item.on {
    background: var(--sel);
    color: var(--hi);
  }
  .small {
    font-size: 11px;
  }
  .bottom {
    display: flex;
    gap: 4px;
    padding: 8px;
    border-top: 1px solid var(--line);
  }
</style>
