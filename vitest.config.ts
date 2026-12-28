import { defineConfig } from 'vitest/config'
import manifest from './package.json' with { type: 'json' }
import { TEST_FILE_PATTERNS } from './tests/test-files.ts'

export default defineConfig({
  define: { __ONEIRON_APP_VERSION__: JSON.stringify(manifest.version) },
  test: {
    environment: 'node',
    setupFiles: ['./tests/pi-agent-dir.ts'],
    include: TEST_FILE_PATTERNS,
    restoreMocks: true,
    clearMocks: true,
    // Windows 上进程启动与文件系统明显更慢，5s 默认值会误杀正常用例
    testTimeout: 30_000,
    hookTimeout: 30_000,
    coverage: {
      provider: 'v8',
      reporter: ['text', 'html', 'lcov'],
      reportsDirectory: 'coverage',
      include: ['src/{shared,main,host}/**/*.ts'],
      exclude: ['**/*.d.ts']
    }
  }
})
