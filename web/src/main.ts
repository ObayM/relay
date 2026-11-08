import { mount } from 'svelte'
import './design/global.css'
import { registerServiceWorker } from './lib/pwa'
import { applyTheme } from './lib/theme'
import App from './App.svelte'

applyTheme()

export default mount(App, { target: document.getElementById('app')! })

registerServiceWorker()
