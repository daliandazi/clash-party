import { heroui } from '@heroui/react'

/**
 * macOS 风格主题。数值取自 macOS Human Interface Guidelines，
 * 目的是让 HeroUI 组件默认就是原生观感，组件层不再需要写任意像素值来对抗默认主题。
 */
export default heroui({
  layout: {
    // tiny=11px caption / small=12px 标签与小控件 / medium=13px 正文与常规控件 / large=15px 分区标题
    fontSize: {
      tiny: '0.6875rem', // 11px
      small: '0.75rem', // 12px
      medium: '0.8125rem', // 13px
      large: '0.9375rem' // 15px
    },
    lineHeight: {
      tiny: '0.875rem', // 14px
      small: '1rem', // 16px
      medium: '1.125rem', // 18px
      large: '1.25rem' // 20px
    },
    // macOS 26 圆角比 26 前略大一档
    radius: {
      small: '0.5rem', // 8px
      medium: '0.625rem', // 10px
      large: '0.875rem' // 14px
    },
    // macOS 只用 hairline，默认的 2px medium 边框在 bordered 控件上过重
    borderWidth: {
      small: '1px',
      medium: '1px',
      large: '2px'
    },
    dividerWeight: '1px',
    disabledOpacity: 0.4,
    hoverOpacity: 0.9,
    // 窗口内几乎不投影，阴影只留给 popover / modal 这类真正浮起的层
    boxShadow: {
      small: '0 1px 2px rgb(0 0 0 / 0.06)',
      medium: '0 4px 12px rgb(0 0 0 / 0.10)',
      large: '0 12px 32px rgb(0 0 0 / 0.16)'
    }
  },
  themes: {
    light: {
      colors: {
        // 内容区底色偏灰、卡片纯白，卡片边界才立得起来（System Settings 的层次做法）
        background: '#F4F4F6',
        // 完整色阶，对应 macOS 标签层级：500 = secondary、400 = tertiary、300 = quaternary。
        // 必须显式给出，否则 text-foreground-500 这类工具类不会被生成。
        foreground: {
          50: '#F4F4F6',
          100: '#E8E8EB',
          200: '#DCDCE0',
          300: '#C4C4C9',
          400: '#A8A8AE',
          500: '#8A8A90',
          600: '#6C6C72',
          700: '#4A4A50',
          800: '#2C2C30',
          900: '#1D1D1F',
          DEFAULT: '#1D1D1F'
        },
        divider: '#D5D5DA',
        overlay: '#000000',
        focus: '#007AFF',
        content1: '#FFFFFF',
        content2: '#F7F7F9',
        content3: '#EFEFF2',
        content4: '#E6E6EB',
        default: {
          50: '#FAFAFB',
          100: '#F2F2F4',
          200: '#E8E8EB',
          300: '#DCDCE0',
          400: '#C4C4C9',
          500: '#A8A8AE',
          600: '#8A8A90',
          700: '#6C6C72',
          800: '#4A4A50',
          900: '#2C2C30',
          DEFAULT: '#E8E8EB',
          foreground: '#1D1D1F'
        },
        primary: {
          50: '#EBF5FF',
          100: '#D6EAFF',
          200: '#ADD4FF',
          300: '#85BFFF',
          400: '#5CA9FF',
          500: '#007AFF',
          600: '#0062CC',
          700: '#004999',
          800: '#003166',
          900: '#001833',
          DEFAULT: '#007AFF',
          foreground: '#FFFFFF'
        },
        secondary: {
          DEFAULT: '#AF52DE',
          foreground: '#FFFFFF'
        },
        // 600 档用于「浅色底 + 深色字」的徽标，保证对比度
        success: {
          100: '#E3F9E5',
          500: '#28CD41',
          600: '#1DA82F',
          700: '#15801F',
          DEFAULT: '#28CD41',
          foreground: '#FFFFFF'
        },
        warning: {
          100: '#FFF3E0',
          500: '#FF9500',
          600: '#D97800',
          700: '#A85C00',
          DEFAULT: '#FF9500',
          foreground: '#FFFFFF'
        },
        danger: {
          100: '#FFE5E3',
          500: '#FF3B30',
          600: '#D92B21',
          700: '#A81E16',
          DEFAULT: '#FF3B30',
          foreground: '#FFFFFF'
        }
      }
    },
    dark: {
      colors: {
        // 画布压到近黑，content1 才有抬升空间。原先 background #1C1C1E 与
        // content1 #2C2C2E 只差 6% 亮度，面板浮不起来，整屏发灰。
        background: '#19191B',
        // 暗色下整条色阶反向，500 仍是「能在深底上读出来的 secondary 灰」
        foreground: {
          50: '#19191B',
          100: '#2C2C2E',
          200: '#3A3A3C',
          300: '#48484A',
          400: '#65656A',
          500: '#8E8E93',
          600: '#AEAEB2',
          700: '#C7C7CC',
          800: '#E5E5EA',
          900: '#F5F5F7',
          DEFAULT: '#F5F5F7'
        },
        divider: '#35353A',
        overlay: '#000000',
        focus: '#0A84FF',
        content1: '#26262A',
        content2: '#323236',
        content3: '#3E3E43',
        content4: '#4A4A50',
        default: {
          50: '#1A1A1C',
          100: '#242426',
          200: '#2E2E31',
          300: '#3A3A3D',
          400: '#4C4C50',
          500: '#65656A',
          600: '#85858A',
          700: '#A5A5AA',
          800: '#C5C5CA',
          900: '#E5E5EA',
          DEFAULT: '#2E2E31',
          foreground: '#F5F5F7'
        },
        primary: {
          50: '#001833',
          100: '#003166',
          200: '#004999',
          300: '#0062CC',
          400: '#0A84FF',
          500: '#0A84FF',
          600: '#5CA9FF',
          700: '#85BFFF',
          800: '#ADD4FF',
          900: '#D6EAFF',
          DEFAULT: '#0A84FF',
          foreground: '#FFFFFF'
        },
        secondary: {
          DEFAULT: '#BF5AF2',
          foreground: '#FFFFFF'
        },
        // 暗色下反过来：600 档要更亮，才能压住深色半透明底
        success: {
          100: '#0E2E13',
          500: '#32D74B',
          600: '#5EE073',
          700: '#8AE99A',
          DEFAULT: '#32D74B',
          foreground: '#000000'
        },
        warning: {
          100: '#3A2400',
          500: '#FF9F0A',
          600: '#FFB443',
          700: '#FFC97A',
          DEFAULT: '#FF9F0A',
          foreground: '#000000'
        },
        danger: {
          100: '#3A1210',
          500: '#FF453A',
          600: '#FF6F66',
          700: '#FF9992',
          DEFAULT: '#FF453A',
          foreground: '#FFFFFF'
        }
      }
    }
  }
})
