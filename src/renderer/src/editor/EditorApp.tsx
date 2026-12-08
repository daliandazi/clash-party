/**
 * 编辑器窗口：一个 Monaco + 顶部工具栏（标题、提示、保存）。
 * 目标来自 URL hash；保存成功后关闭窗口（窗口随即销毁、释放 WebView）。
 * ⌘S 保存，Esc 在没有未保存修改时关闭。
 */
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import * as monaco from 'monaco-editor'
import { configureMonacoYaml } from 'monaco-yaml'
import metaSchema from 'meta-json-schema/schemas/meta-json-schema.json'
import pac from 'types-pac/pac.d.ts?raw'
import { closeEditor } from '@renderer/utils/ipc'
import { loadContent, saveContent } from './io'
import { isReadOnly, languageOf, parseTarget, saveHint, type EditorTarget } from './targets'

let monacoReady = false

/** Clash 配置的 YAML 补全与校验（与旧版编辑器一致，包含覆写的 +/!/后缀语法）。 */
function setupMonaco(): void {
  if (monacoReady) return
  const prepend = '“+”开头表示将内容插入到原数组前面'
  const append = '“+”结尾表示将内容追加到原数组后面'
  configureMonacoYaml(monaco, {
    validate: true,
    enableSchemaRequest: false,
    schemas: [
      {
        uri: 'http://example.com/meta-json-schema.json',
        fileMatch: ['**/*.clash.yaml'],
        // @ts-ignore 类型为 JSONSchema7
        schema: {
          ...metaSchema,
          patternProperties: {
            '\\+rules': { type: 'array', $ref: '#/definitions/rules', description: prepend },
            'rules\\+': { type: 'array', $ref: '#/definitions/rules', description: append },
            '\\+proxies': { type: 'array', $ref: '#/definitions/proxies', description: prepend },
            'proxies\\+': { type: 'array', $ref: '#/definitions/proxies', description: append },
            '\\+proxy-groups': {
              type: 'array',
              $ref: '#/definitions/proxy-groups',
              description: prepend
            },
            'proxy-groups\\+': {
              type: 'array',
              $ref: '#/definitions/proxy-groups',
              description: append
            },
            '^\\+': { type: 'array', description: prepend },
            '\\+$': { type: 'array', description: append },
            '!$': { type: 'object', description: '“!”结尾表示强制覆盖该项而不进行递归合并' }
          }
        }
      }
    ]
  })
  monaco.languages.typescript.javascriptDefaults.addExtraLib(pac, 'pac.d.ts')
  monacoReady = true
}

function prefersDark(): boolean {
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

const EditorApp: React.FC = () => {
  const target = useMemo<EditorTarget | null>(() => parseTarget(window.location.hash), [])
  const hostRef = useRef<HTMLDivElement>(null)
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null)
  const savedRef = useRef('')
  const [dirty, setDirty] = useState(false)
  const [status, setStatus] = useState<'loading' | 'ready' | 'saving' | 'error'>('loading')
  const [message, setMessage] = useState('')
  const readOnly = target ? isReadOnly(target.kind) : true

  // 创建编辑器并载入内容
  useEffect(() => {
    if (!target || !hostRef.current) return
    setupMonaco()
    const language = languageOf(target)
    // .clash.yaml 后缀让 YAML schema 生效
    const uri = monaco.Uri.parse(
      `inmemory://editor/${target.kind}-${Date.now()}.${language === 'yaml' ? 'clash.yaml' : language === 'javascript' ? 'js' : 'txt'}`
    )
    const model = monaco.editor.createModel('', language === 'text' ? 'plaintext' : language, uri)
    const editor = monaco.editor.create(hostRef.current, {
      model,
      theme: prefersDark() ? 'vs-dark' : 'vs',
      automaticLayout: true,
      readOnly,
      tabSize: 2,
      minimap: { enabled: false },
      mouseWheelZoom: true,
      renderValidationDecorations: 'on',
      quickSuggestions: { strings: true, comments: true, other: true },
      fontFamily:
        'JetBrains Mono, "SF Mono", Menlo, Monaco, monospace, "Apple Color Emoji", "PingFang SC"',
      fontSize: 13,
      smoothScrolling: true,
      scrollBeyondLastLine: false
    })
    editorRef.current = editor
    const sub = editor.onDidChangeModelContent(() => {
      setDirty(editor.getValue() !== savedRef.current)
    })
    const media = window.matchMedia('(prefers-color-scheme: dark)')
    const onScheme = (): void => monaco.editor.setTheme(prefersDark() ? 'vs-dark' : 'vs')
    media.addEventListener('change', onScheme)

    let cancelled = false
    loadContent(target)
      .then((text) => {
        if (cancelled) return
        savedRef.current = text
        editor.setValue(text)
        setDirty(false)
        setStatus('ready')
        editor.focus()
      })
      .catch((e) => {
        if (cancelled) return
        setStatus('error')
        setMessage('读取失败：' + String(e))
      })

    return () => {
      cancelled = true
      media.removeEventListener('change', onScheme)
      sub.dispose()
      editor.dispose()
      model.dispose()
      editorRef.current = null
    }
  }, [target, readOnly])

  const close = useCallback(() => {
    void closeEditor().catch(() => window.close())
  }, [])

  const save = useCallback(async () => {
    const editor = editorRef.current
    if (!target || !editor || readOnly) return
    setStatus('saving')
    setMessage('')
    const content = editor.getValue()
    try {
      await saveContent(target, content)
      savedRef.current = content
      setDirty(false)
      close()
    } catch (e) {
      setStatus('ready')
      setMessage('保存失败：' + String(e))
    }
  }, [close, readOnly, target])

  // ⌘S / Ctrl+S 保存；Esc 无改动时关闭
  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's') {
        e.preventDefault()
        void save()
      } else if (e.key === 'Escape' && !dirty) {
        e.preventDefault()
        close()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [close, dirty, save])

  if (!target) {
    return <div className="ed-empty">没有要编辑的内容</div>
  }

  return (
    <div className="ed">
      <header className="ed-bar">
        <div className="ed-titles">
          <div className="ed-title">
            {target.title || '编辑'}
            {dirty ? <span className="ed-dot" aria-label="未保存" /> : null}
          </div>
          <div className={message ? 'ed-hint err' : 'ed-hint'}>
            {message || saveHint(target.kind)}
          </div>
        </div>
        <div className="ed-actions">
          <button className="ed-btn" onClick={close}>
            {readOnly ? '关闭' : '取消'}
          </button>
          {readOnly ? null : (
            <button
              className="ed-btn primary"
              disabled={status !== 'ready' || !dirty}
              onClick={() => void save()}
            >
              {status === 'saving' ? '保存中…' : '保存'}
            </button>
          )}
        </div>
      </header>
      <div className="ed-host" ref={hostRef}>
        {status === 'loading' ? <div className="ed-loading">读取中…</div> : null}
      </div>
    </div>
  )
}

export default EditorApp
