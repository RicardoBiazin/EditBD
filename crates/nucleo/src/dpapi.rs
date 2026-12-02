//! DPAPI do Windows: protege bytes com a conta do usuário atual.
//! O resultado só abre na mesma conta do Windows, no mesmo PC.

use crate::erro::{Erro, Resultado};

#[cfg(windows)]
pub fn proteger(dados: &[u8], entropia: &[u8]) -> Resultado<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    let entrada = CRYPT_INTEGER_BLOB {
        cbData: dados.len() as u32,
        pbData: dados.as_ptr() as *mut u8,
    };
    let ent = CRYPT_INTEGER_BLOB {
        cbData: entropia.len() as u32,
        pbData: entropia.as_ptr() as *mut u8,
    };
    let mut saida = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: os ponteiros apontam para fatias vivas durante a chamada; a saída
    // é alocada pelo sistema e liberada com LocalFree logo após a cópia.
    unsafe {
        let ok = CryptProtectData(
            &entrada,
            std::ptr::null(),
            &ent,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut saida,
        );
        if ok == 0 {
            return Err(Erro::Cofre(
                "o Windows (DPAPI) recusou proteger a chave do cofre".into(),
            ));
        }
        let v = std::slice::from_raw_parts(saida.pbData, saida.cbData as usize).to_vec();
        LocalFree(saida.pbData as *mut core::ffi::c_void);
        Ok(v)
    }
}

#[cfg(windows)]
pub fn desproteger(dados: &[u8], entropia: &[u8]) -> Resultado<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let entrada = CRYPT_INTEGER_BLOB {
        cbData: dados.len() as u32,
        pbData: dados.as_ptr() as *mut u8,
    };
    let ent = CRYPT_INTEGER_BLOB {
        cbData: entropia.len() as u32,
        pbData: entropia.as_ptr() as *mut u8,
    };
    let mut saida = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: igual a `proteger`.
    unsafe {
        let ok = CryptUnprotectData(
            &entrada,
            std::ptr::null_mut(),
            &ent,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut saida,
        );
        if ok == 0 {
            return Err(Erro::Cofre(
                "este cofre foi criado por outra conta do Windows ou em outro PC e não pode ser aberto aqui"
                    .into(),
            ));
        }
        let v = std::slice::from_raw_parts(saida.pbData, saida.cbData as usize).to_vec();
        // Apaga a cópia do sistema antes de devolver a memória.
        std::ptr::write_bytes(saida.pbData, 0, saida.cbData as usize);
        LocalFree(saida.pbData as *mut core::ffi::c_void);
        Ok(v)
    }
}

#[cfg(not(windows))]
pub fn proteger(_dados: &[u8], _entropia: &[u8]) -> Resultado<Vec<u8>> {
    Err(Erro::Indisponivel(
        "a proteção por conta do Windows (DPAPI) só existe no Windows; use senha-mestra".into(),
    ))
}

#[cfg(not(windows))]
pub fn desproteger(_dados: &[u8], _entropia: &[u8]) -> Resultado<Vec<u8>> {
    Err(Erro::Indisponivel(
        "a proteção por conta do Windows (DPAPI) só existe no Windows; use senha-mestra".into(),
    ))
}

#[cfg(all(test, windows))]
mod testes {
    use super::*;

    #[test]
    fn ida_e_volta() {
        let seg = b"chave-secreta-de-32-bytes-123456";
        let p = proteger(seg, b"EditBD").unwrap();
        assert_ne!(&p[..], &seg[..]);
        assert!(!p.windows(seg.len()).any(|w| w == seg));
        assert_eq!(desproteger(&p, b"EditBD").unwrap(), seg);
    }

    #[test]
    fn entropia_errada_falha() {
        let p = proteger(b"abc", b"um").unwrap();
        assert!(desproteger(&p, b"outro").is_err());
    }

    #[test]
    fn lixo_falha() {
        assert!(desproteger(b"nao e um blob", b"EditBD").is_err());
    }
}
