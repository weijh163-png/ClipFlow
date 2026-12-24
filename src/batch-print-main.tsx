import React from 'react'
import ReactDOM from 'react-dom/client'
import { ThemeProvider } from './lib/theme-context'
import BatchPrintApp from './batch-print-app'
import './index.css'
import './finance-ui.css'
import './finance-motion.css'

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode><ThemeProvider><BatchPrintApp /></ThemeProvider></React.StrictMode>,
)
