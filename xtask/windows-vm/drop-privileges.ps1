# Put before the command of a `run`. A sign-in over SSH comes with an administrator's
# privileges to back up, restore and take over files turned on, with which a program reads
# and writes past every access list. They are turned off here, as they are in a sign-in at
# the screen and on CI's runner, for this process and what it starts.
Add-Type -ErrorAction Stop -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Privilege {
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    struct State { public int Count; public long Id; public int Attributes; }
    [DllImport("kernel32")]
    static extern IntPtr GetCurrentProcess();
    [DllImport("advapi32", SetLastError = true)]
    static extern bool OpenProcessToken(IntPtr process, int access, out IntPtr token);
    [DllImport("advapi32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool LookupPrivilegeValue(string system, string name, out long id);
    [DllImport("advapi32", SetLastError = true)]
    static extern bool AdjustTokenPrivileges(IntPtr token, bool all, ref State state,
        int length, IntPtr before, IntPtr needed);
    public static int Off(string name) {
        IntPtr token;
        State state = new State();
        state.Count = 1;
        if (!OpenProcessToken(GetCurrentProcess(), 0x28, out token)
            || !LookupPrivilegeValue(null, name, out state.Id))
            return Marshal.GetLastWin32Error();
        AdjustTokenPrivileges(token, false, ref state, 0, IntPtr.Zero, IntPtr.Zero);
        return Marshal.GetLastWin32Error();
    }
}
'@
foreach ($name in 'SeBackupPrivilege', 'SeRestorePrivilege', 'SeTakeOwnershipPrivilege') {
    $code = [Privilege]::Off($name)
    # 1300: the account does not hold it, which is as good.
    if (@(0, 1300) -notcontains $code) { throw "could not turn $name off: error $code" }
}
