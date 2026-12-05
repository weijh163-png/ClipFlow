import React from 'react'
import ReactDOM from 'react-dom/client'
import App from './invoice-recon-app'
import { ThemeProvider } from './lib/theme-context'
import './index.css'
import './finance-ui.css'
import './finance-motion.css'

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <ThemeProvider><App /></ThemeProvider>
  </React.StrictMode>
)
