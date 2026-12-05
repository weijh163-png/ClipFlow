import React from 'react'
import ReactDOM from 'react-dom/client'
import BankReconApp from './bank-recon-app'
import { ThemeProvider } from './lib/theme-context'
import './index.css'
import './finance-ui.css'
import './finance-motion.css'
ReactDOM.createRoot(document.getElementById('root')!).render(<React.StrictMode><ThemeProvider><BankReconApp /></ThemeProvider></React.StrictMode>)
