import os from 'os'
import { afterEach, describe, expect, it, vi } from 'vitest'

const execFileMock = vi.hoisted(() => vi.fn())
vi.mock('child_process', async (importOriginal) => ({
  ...(await importOriginal<typeof import('child_process')>()),
  execFile: execFileMock
}))

const { app, dialog, net, Notification } = await import('../electron-shim')

afterEach(() => {
  vi.restoreAllMocks()
  execFileMock.mockReset()
})

function iface(internal: boolean): os.NetworkInterfaceInfo {
  return {
    address: internal ? '127.0.0.1' : '192.168.1.2',
    netmask: '255.255.255.0',
    family: 'IPv4',
    mac: '00:00:00:00:00:00',
    internal,
    cidr: null
  }
}

describe('net.isOnline', () => {
  it('有非回环网卡时返回 true', () => {
    vi.spyOn(os, 'networkInterfaces').mockReturnValue({ lo0: [iface(true)], en0: [iface(false)] })
    expect(net.isOnline()).toBe(true)
  })

  it('只有回环网卡时返回 false', () => {
    vi.spyOn(os, 'networkInterfaces').mockReturnValue({ lo0: [iface(true)] })
    expect(net.isOnline()).toBe(false)
  })

  it('网卡列表为空时返回 false', () => {
    vi.spyOn(os, 'networkInterfaces').mockReturnValue({})
    expect(net.isOnline()).toBe(false)
  })
})

describe('app', () => {
  it('补齐了业务代码调用的方法', () => {
    expect(app.isReady()).toBe(true)
    expect(app.setAsDefaultProtocolClient()).toBe(true)
    expect(typeof app.getLocale()).toBe('string')
    expect(typeof app.exit).toBe('function')
  })

  it('getLocale 把 LANG 转成 BCP 47 形式', () => {
    vi.stubEnv('LANG', 'en_US.UTF-8')
    expect(app.getLocale()).toBe('en-US')
    vi.unstubAllEnvs()
  })
})

describe('dialog', () => {
  it('异步对话框按用户取消返回，不抛错', async () => {
    await expect(dialog.showOpenDialog()).resolves.toEqual({ canceled: true, filePaths: [] })
    await expect(dialog.showSaveDialog()).resolves.toMatchObject({ canceled: true })
    await expect(dialog.showMessageBox()).resolves.toMatchObject({ response: 0 })
  })

  it('showErrorBox 写错误日志而不是抛错', () => {
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {})
    dialog.showErrorBox('标题', '内容')
    expect(spy).toHaveBeenCalledWith('[dialog] 标题: 内容')
  })
})

describe('Notification', () => {
  it.runIf(process.platform === 'darwin')('show 通过 osascript 发通知，参数经过转义', () => {
    new Notification({ title: 'A"B', body: 'x' }).show()
    expect(execFileMock).toHaveBeenCalledOnce()
    const [cmd, args] = execFileMock.mock.calls[0]
    expect(cmd).toBe('/usr/bin/osascript')
    expect(args).toEqual(['-e', 'display notification "x" with title "A\\"B"'])
  })

  it('缺省参数时不抛错', () => {
    expect(() => new Notification().show()).not.toThrow()
  })
})
