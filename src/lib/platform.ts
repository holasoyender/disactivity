export interface PlatformExecutable {
    name: string
    os?: string
}

export function executableOsForPlatform(platform: string): string {
    switch (platform) {
        case "windows":
            return "win32"
        case "macos":
            return "darwin"
        default:
            return "linux"
    }
}

export function isMacAppExecutableName(name: string): boolean {
    const trimmed = name.trim()
    if (trimmed.startsWith(">")) return false
    const lower = trimmed.toLowerCase()
    return lower.endsWith(".app") || lower.includes(".app/")
}

export function getPlatformExecutables<T extends PlatformExecutable>(
    executables: T[] | null | undefined,
    platform: string
): T[] {
    const os = executableOsForPlatform(platform)
    return (executables || []).filter((exe) => {
        if (exe.os !== os) return false
        if (platform === "macos") return isMacAppExecutableName(exe.name)
        if (exe.name.startsWith(">")) return false
        return true
    })
}
