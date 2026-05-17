import MainApp from './components/main-app'
import { ThemeProvider } from './lib/theme-context'
import { SettingsProvider } from './lib/settings-context'

export default function App() {
  return (
    <ThemeProvider>
      <SettingsProvider>
        <MainApp />
      </SettingsProvider>
    </ThemeProvider>
  )
}
