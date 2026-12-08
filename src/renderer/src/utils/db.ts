/**
 * 流量统计数据源：由 Rust 常驻记录（src-tauri/src/traffic_stats.rs），这里只负责读取。
 *
 * 原先写在旧主窗口的 IndexedDB 里，主窗口不开就不记；改到 Rust 后界面开不开都记。
 * 接口保持 `iterate` / `clearAll` 不变，dataUsage.ts 的统计函数无需改动。
 * 旧 IndexedDB 里的历史数据不迁移（只保留 30 天，且自 2026-12-04 起已停止写入）。
 */
import { clearTraffic, queryTraffic } from './ipc'

export interface DataUsageLog {
  timestamp: number
  sourceIP: string
  host: string
  outbound: string
  process: string
  upload: number
  download: number
}

export class DataUsageDB {
  /** 按时间范围逐行回调（Rust 已按分钟聚合，行数远少于原先的逐条记录）。 */
  async iterate(
    startTime: number,
    endTime: number,
    callback: (log: DataUsageLog) => void
  ): Promise<void> {
    const rows = await queryTraffic(startTime, endTime)
    for (const row of rows) callback(row)
  }

  async clearAll(): Promise<void> {
    await clearTraffic()
  }
}

export const db = new DataUsageDB()
