import React from 'react'
import ReactDOM from 'react-dom/client'
import KnowledgeApp from './business-library'
import { ThemeProvider } from './lib/theme-context'
import './index.css'
import './finance-motion.css'

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <ThemeProvider>
      <KnowledgeApp />
    </ThemeProvider>
  </React.StrictMode>,
)
