import { createRoot } from 'react-dom/client'
import App from './App.js'
import { applyTheme, resolveTheme } from './theme.js'
import './styles.css'

// Noch vor dem ersten Render, sonst blitzt beim Start kurz die helle Oberfläche auf.
applyTheme(resolveTheme())

createRoot(document.getElementById('root')!).render(<App />)
