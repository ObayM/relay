<script lang="ts">
  import { openMailto } from '../lib/compose.svelte'
  import { linkify, splitPlainQuotes } from '../lib/plain'

  let { text, onHover }: { text: string; onHover: (url: string | null) => void } = $props()

  const blocks = $derived(splitPlainQuotes(text))

  function mailto(e: MouseEvent, href: string | undefined) {
    if (!href || !/^mailto:/i.test(href)) return
    e.preventDefault()
    void openMailto(href)
  }
</script>

{#snippet lines(t: string)}{#each linkify(t) as s}{#if s.href}<a href={s.href} target="_blank" rel="noopener noreferrer" onclick={(e) => mailto(e, s.href)} onmouseenter={() => onHover(s.href ?? null)} onmouseleave={() => onHover(null)}>{s.text}</a>{:else}{s.text}{/if}{/each}{/snippet}

<div class="plain">
  {#each blocks as b}
    {#if b.quote}
      <details>
        <summary aria-label="Show quoted text">•••</summary>
        <div class="quoted">{@render lines(b.text)}</div>
      </details>
    {:else}
      <div class="t">{@render lines(b.text)}</div>
    {/if}
  {/each}
</div>

<style>
  .plain {
    font-size: 14px;
    line-height: 24px;
    overflow-wrap: anywhere;
    color: var(--text);
  }
  .t,
  .quoted {
    white-space: pre-wrap;
    unicode-bidi: plaintext;
    text-align: start;
  }
  a {
    color: var(--accent);
  }
  details {
    margin: 4px 0;
  }
  summary {
    display: inline-block;
    list-style: none;
    cursor: pointer;
    padding: 0 8px;
    border-radius: var(--radius);
    background: var(--hover);
    color: var(--text-2);
    font-size: 12px;
    line-height: 18px;
    letter-spacing: 1px;
    user-select: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  .quoted {
    margin-top: 8px;
    padding-left: 14px;
    border-left: 3px solid var(--control);
    color: var(--text-2);
  }
</style>
