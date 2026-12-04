import { createRoot } from 'react-dom/client'
import './index.css'
import App from './App.tsx'
import { SettingsWindow } from './components/SettingsWindow.tsx'

// No StrictMode: its double effects would double-register Tauri listeners and
// skew latency measurements in dev.
// One bundle, two windows: the launcher panel and the Settings window.
const isSettings = new URLSearchParams(location.search).get('window') === 'settings'
if (isSettings) document.documentElement.classList.add('settings-html')
createRoot(document.getElementById('root')!).render(isSettings ? <SettingsWindow /> : <App />)
