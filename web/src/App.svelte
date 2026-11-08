<script lang="ts">
  let health = $state<string>('checking…')

  fetch('/health')
    .then((r) => r.json())
    .then((h) => (health = h.status))
    .catch(() => (health = 'unreachable'))
</script>

<main>
  <h1>Relay</h1>
  <p>Server: {health}</p>
</main>

<style>
  main {
    max-width: 40rem;
    margin: 20vh auto 0;
    padding: 0 var(--space-4);
  }
  h1 {
    font-size: var(--text-xl);
    font-weight: 600;
  }
  p {
    color: var(--fg-muted);
  }
</style>
