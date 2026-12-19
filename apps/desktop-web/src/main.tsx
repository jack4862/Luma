import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
// 基础样式必须先于任何组件样式加载，保证组件内的尺寸覆盖（如 .episode__poster）生效。
import './styles/tokens.css';
import './styles/base.css';
import './styles/ui.css';
import { App } from './app/App';
import { PlayerOverlay } from './app/PlayerOverlay';
import { AppProviders } from './app/providers';
import { queryClient } from './app/queryClient';
import { windowLabel } from './app/windowControls';

type WindowKind = 'main' | 'overlay';

/** 窗口 label 决定渲染哪一棵根；浏览器调试时用 `?window=overlay` 兜底。 */
function resolveWindow(): WindowKind {
  const label = windowLabel();
  if (label === 'overlay') return 'overlay';
  if (label !== null) return 'main';
  return new URLSearchParams(window.location.search).get('window') === 'overlay' ? 'overlay' : 'main';
}

const root = document.getElementById('root');
if (root) {
  const target = resolveWindow();
  document.documentElement.dataset.window = target;
  createRoot(root).render(
    <StrictMode>
      <AppProviders client={queryClient}>
        {target === 'overlay' ? <PlayerOverlay /> : <App />}
      </AppProviders>
    </StrictMode>,
  );
}
