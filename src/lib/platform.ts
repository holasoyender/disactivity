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
    const lower = name.toLowerCase()
    if (lower.startsWith(">")) return false
    return lower.endsWith(".app") || lower.includes(".app/")
}

export function getPlatformExecutables<T extends PlatformExecutable>(
    executables: T[] | null | undefined,
    platform: string
): T[] {
    const os = executableOsForPlatform(platform)
    return (executables || []).filter((exe) => {
        if (exe.os !== os) return false
        if (exe.name.startsWith(">")) return false
        if (platform === "macos" && !isMacAppExecutableName(exe.name)) return false
        return true
    })
}
