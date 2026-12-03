import { createRoot } from 'react-dom/client'
import './index.css'
import App from './App.tsx'

// No StrictMode: its double effects would double-register Tauri listeners and
// skew latency measurements in dev.
createRoot(document.getElementById('root')!).render(<App />)
