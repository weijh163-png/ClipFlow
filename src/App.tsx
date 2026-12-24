import { lazy, Suspense, type ComponentType } from 'react'
import { ThemeProvider } from './lib/theme-context'
import { SettingsProvider } from './lib/settings-context'

const QuickAccessDesktop = lazy(() => import('./components/quick-access-desktop'))
const AiNewsApp = lazy(() => import('./ai-news-app'))

function LoadingFallback() {
  return (
    <div className="h-screen flex flex-col bg-background animate-pulse">
      <div className="h-9 bg-secondary/50" />
      <div className="flex-1 p-3 space-y-2">
        <div className="h-8 bg-secondary/30 rounded-lg" />
        <div className="h-6 bg-secondary/30 rounded-lg w-2/3" />
        <div className="h-20 bg-secondary/20 rounded-xl" />
        <div className="h-20 bg-secondary/20 rounded-xl" />
      </div>
      <div className="h-10 bg-secondary/30" />
    </div>
  )
}

export function AuxiliaryWindow({ params }: { params: URLSearchParams }) {
  if (params.has('quick-access')) return <Suspense fallback={null}><QuickAccessDesktop /></Suspense>
  return <ThemeProvider><Suspense fallback={<LoadingFallback />}><AiNewsApp /></Suspense></ThemeProvider>
}

export default function App({ MainApp }: { MainApp: ComponentType }) {
  return (
    <ThemeProvider>
      <SettingsProvider>
        <MainApp />
      </SettingsProvider>
    </ThemeProvider>
  )
}
