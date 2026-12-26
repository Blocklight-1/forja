//! Ventana: Job Object para los procesos hijos y posición guardada de la ventana.

/// Mete a Forja en un Job Object que mata a todos sus descendientes cuando Forja muere, aunque sea
/// de golpe (cuelgue, Administrador de tareas). Sin esto, flutter run y los servidores LSP quedarían vivos.
#[cfg(windows)]
pub(crate) fn kill_children_on_exit() {
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
    // SAFETY: llamadas Win32 con punteros a una estructura local del tamaño que se indica.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        // BREAKAWAY_OK: otra Forja (instalada, actualizada o reiniciada) puede salir del job y sobrevivir a esta.
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size);
        AssignProcessToJobObject(job, GetCurrentProcess());
        // El handle no se cierra: lo cierra Windows al morir Forja, y entonces mata a los hijos.
    }
}

/// Abre otra Forja que sigue viva al cerrar esta (fuera del Job Object de `kill_children_on_exit`).
pub(crate) fn spawn_free(exe: &std::path::Path) -> std::io::Result<()> {
    let mut c = std::process::Command::new(exe);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0100_0000); // CREATE_BREAKAWAY_FROM_JOB
    c.spawn().map(|_| ())
}

/// Posición de la ventana con las funciones de Windows: conservan el monitor, el tamaño sin maximizar y si estaba
/// maximizada aunque se movió así a otro monitor (Win+Mayús+→), y si ese monitor ya no está, la traen a uno que sí.
#[cfg(windows)]
pub(crate) mod placement {
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        UI::WindowsAndMessaging::*,
    };

    pub fn visible(hwnd: HWND) -> bool {
        unsafe { IsWindowVisible(hwnd) != 0 }
    }

    pub fn maximize(hwnd: HWND) {
        unsafe { ShowWindow(hwnd, SW_MAXIMIZE) };
    }

    pub fn hwnd(frame: &eframe::Frame) -> Option<HWND> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match frame.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    /// `[maximizada, izquierda, arriba, derecha, abajo]`.
    pub fn get(hwnd: HWND) -> Option<[i32; 5]> {
        let mut wp: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        wp.length = size_of::<WINDOWPLACEMENT>() as u32;
        if unsafe { GetWindowPlacement(hwnd, &mut wp) } == 0 {
            return None;
        }
        // Si se cerró minimizada, vuelve como estaba antes de minimizarla.
        let max = wp.showCmd == SW_SHOWMAXIMIZED as u32 || wp.showCmd == SW_SHOWMINIMIZED as u32 && wp.flags & WPF_RESTORETOMAXIMIZED != 0;
        let r = wp.rcNormalPosition;
        Some([max as i32, r.left, r.top, r.right, r.bottom])
    }

    /// Soltar Alt sola no mete la ventana en el modo menú del sistema (Windows se quedaba la tecla siguiente);
    /// Forja usa ese Alt para su propia barra de menús. Alt+Espacio sigue abriendo el menú de la ventana.
    pub fn no_alt_menu(hwnd: HWND) {
        use windows_sys::Win32::{
            Foundation::{LPARAM, LRESULT, WPARAM},
            UI::Shell::{DefSubclassProc, SetWindowSubclass},
        };
        unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
            if msg == WM_SYSCOMMAND && (w & 0xFFF0) == SC_KEYMENU as usize && l == 0 {
                return 0;
            }
            unsafe { DefSubclassProc(h, msg, w, l) }
        }
        unsafe { SetWindowSubclass(hwnd, Some(proc), 1, 0) };
    }

    /// Pone la posición y el tamaño sin mostrar la ventana (eframe la muestra tras el primer frame).
    pub fn set(hwnd: HWND, [_, left, top, right, bottom]: [i32; 5]) {
        let wp = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            flags: 0,
            showCmd: SW_HIDE as u32,
            ptMinPosition: POINT { x: -1, y: -1 },
            ptMaxPosition: POINT { x: -1, y: -1 },
            rcNormalPosition: RECT { left, top, right, bottom },
        };
        unsafe { SetWindowPlacement(hwnd, &wp) };
    }
}
