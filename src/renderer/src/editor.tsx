import React from 'react'
import ReactDOM from 'react-dom/client'
import EditorApp from './editor/EditorApp'
import './editor/editor.css'

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
  <React.StrictMode>
    <EditorApp />
  </React.StrictMode>
)
