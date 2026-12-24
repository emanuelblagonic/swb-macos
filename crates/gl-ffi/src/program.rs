//! Shaders, programs and uniforms (ADR 0060 section 8). The GPU process
//! compiles the checker's output (ADR 0061), reads the status and the logs
//! for `ProgramFailed`, and resolves the uniform locations once after a
//! link.

use std::ffi::{CString, c_char};

use crate::Error;
use crate::consts::{GL_COMPILE_STATUS, GL_INFO_LOG_LENGTH, GL_LINK_STATUS};
use crate::context::GlContext;
use crate::handles::{Program, Shader, UniformLocation};

// macOS: the version line of the source (ADR 0179).
#[cfg(target_os = "macos")]
#[path = "mac/shaders.rs"]
mod mac;

/// The longest log that is read (the GPU process cuts logs at 30 KiB for
/// its messages, ADR 0060 section 6).
const MAX_LOG: i32 = 1 << 20;

impl GlContext {
    /// `glCreateShader` of `VERTEX_SHADER` or `FRAGMENT_SHADER`.
    pub fn create_shader(&self, kind: u32) -> Result<Shader, Error> {
        let gl = self.gl()?;
        // SAFETY: one enum.
        let name = unsafe { (gl.create_shader)(kind) };
        if name == 0 {
            return Err(Error::Refused("glCreateShader failed"));
        }
        Ok(Shader::new(name, self.id))
    }

    /// `glDeleteShader` (the driver keeps it while a program has it).
    pub fn delete_shader(&self, shader: Shader) -> Result<(), Error> {
        let name = shader.into_name_in(self.id)?;
        let gl = self.gl()?;
        // SAFETY: one name.
        unsafe { (gl.delete_shader)(name) };
        Ok(())
    }

    /// `glShaderSource` with one string of the given length (no NUL needed).
    pub fn shader_source(&self, shader: &Shader, source: &[u8]) -> Result<(), Error> {
        let name = shader.name_in(self.id)?;
        #[cfg(target_os = "macos")]
        let source = &*mac::for_driver(source);
        let length = i32::try_from(source.len()).map_err(|_| Error::Refused("source length"))?;
        let gl = self.gl()?;
        let pointer: *const c_char = source.as_ptr().cast();
        // SAFETY: one string; the driver reads `length` bytes of it, the
        // slice's length (OpenGL ES 3.0.6 §2.12.2).
        unsafe { (gl.shader_source)(name, 1, &raw const pointer, &raw const length) };
        Ok(())
    }

    /// `glCompileShader`.
    pub fn compile_shader(&self, shader: &Shader) -> Result<(), Error> {
        let name = shader.name_in(self.id)?;
        let gl = self.gl()?;
        // SAFETY: one name.
        unsafe { (gl.compile_shader)(name) };
        Ok(())
    }

    /// `COMPILE_STATUS` of the shader.
    pub fn compile_status(&self, shader: &Shader) -> Result<bool, Error> {
        Ok(self.shader_integer(shader, GL_COMPILE_STATUS)? == 1)
    }

    /// `glGetShaderInfoLog`.
    pub fn shader_info_log(&self, shader: &Shader) -> Result<String, Error> {
        let name = shader.name_in(self.id)?;
        let length = self.shader_integer(shader, GL_INFO_LOG_LENGTH)?;
        self.info_log(name, length, self.gl()?.get_shader_info_log)
    }

    /// `glGetShaderiv` of a query with one value (the callers name only
    /// such queries).
    fn shader_integer(&self, shader: &Shader, pname: u32) -> Result<i32, Error> {
        let name = shader.name_in(self.id)?;
        let gl = self.gl()?;
        let mut value = 0;
        // SAFETY: COMPILE_STATUS and INFO_LOG_LENGTH give one integer.
        unsafe { (gl.get_shaderiv)(name, pname, &raw mut value) };
        Ok(value)
    }

    /// A log of up to `length` bytes with `read` (`glGet*InfoLog`).
    fn info_log(
        &self,
        name: u32,
        length: i32,
        read: unsafe extern "C" fn(u32, i32, *mut i32, *mut c_char),
    ) -> Result<String, Error> {
        if length <= 0 {
            return Ok(String::new());
        }
        let length = length.min(MAX_LOG);
        self.gl()?;
        let mut buffer = vec![0u8; length as usize];
        let mut written = 0;
        // SAFETY: room for `length` bytes, the size passed; the driver
        // writes at most that many with the NUL.
        unsafe { read(name, length, &raw mut written, buffer.as_mut_ptr().cast()) };
        buffer.truncate(written.clamp(0, length) as usize);
        Ok(String::from_utf8_lossy(&buffer).into_owned())
    }

    /// `glCreateProgram`.
    pub fn create_program(&self) -> Result<Program, Error> {
        let gl = self.gl()?;
        // SAFETY: no arguments.
        let name = unsafe { (gl.create_program)() };
        if name == 0 {
            return Err(Error::Refused("glCreateProgram failed"));
        }
        Ok(Program::new(name, self.id))
    }

    /// `glDeleteProgram` (the driver keeps it while it is in use).
    pub fn delete_program(&self, program: Program) -> Result<(), Error> {
        let name = program.into_name_in(self.id)?;
        let gl = self.gl()?;
        // A program that captures lives until its capture ends
        // (`transform_feedback.rs`).
        if !self.feedback_keeps_program(name) {
            // SAFETY: one name.
            unsafe { (gl.delete_program)(name) };
        }
        Ok(())
    }

    /// `glAttachShader`.
    pub fn attach_shader(&self, program: &Program, shader: &Shader) -> Result<(), Error> {
        let (program, shader) = (program.name_in(self.id)?, shader.name_in(self.id)?);
        let gl = self.gl()?;
        // SAFETY: two names.
        unsafe { (gl.attach_shader)(program, shader) };
        Ok(())
    }

    /// `glDetachShader`.
    pub fn detach_shader(&self, program: &Program, shader: &Shader) -> Result<(), Error> {
        let (program, shader) = (program.name_in(self.id)?, shader.name_in(self.id)?);
        let gl = self.gl()?;
        // SAFETY: two names.
        unsafe { (gl.detach_shader)(program, shader) };
        Ok(())
    }

    /// `glLinkProgram`.
    pub fn link_program(&self, program: &Program) -> Result<(), Error> {
        let name = program.name_in(self.id)?;
        self.feedback_allows_link(name)?;
        let gl = self.gl()?;
        // SAFETY: one name.
        unsafe { (gl.link_program)(name) };
        Ok(())
    }

    /// `LINK_STATUS` of the program.
    pub fn link_status(&self, program: &Program) -> Result<bool, Error> {
        Ok(self.program_integer(program, GL_LINK_STATUS)? == 1)
    }

    /// `glGetProgramInfoLog`.
    pub fn program_info_log(&self, program: &Program) -> Result<String, Error> {
        let name = program.name_in(self.id)?;
        let length = self.program_integer(program, GL_INFO_LOG_LENGTH)?;
        self.info_log(name, length, self.gl()?.get_program_info_log)
    }

    /// `glGetProgramiv` of a query with one value (the callers name only
    /// such queries; `COMPUTE_WORK_GROUP_SIZE` of OpenGL ES 3.1 gives three).
    fn program_integer(&self, program: &Program, pname: u32) -> Result<i32, Error> {
        let name = program.name_in(self.id)?;
        let gl = self.gl()?;
        let mut value = 0;
        // SAFETY: LINK_STATUS and INFO_LOG_LENGTH give one integer.
        unsafe { (gl.get_programiv)(name, pname, &raw mut value) };
        Ok(value)
    }

    /// `glUseProgram`; `None` for 0.
    pub fn use_program(&self, program: Option<&Program>) -> Result<(), Error> {
        let name = program.map_or(Ok(0), |p| p.name_in(self.id))?;
        self.feedback_allows_use_program()?;
        let gl = self.gl()?;
        // SAFETY: one name.
        unsafe { (gl.use_program)(name) };
        Ok(())
    }

    /// `glGetUniformLocation`; `None` for -1 (not an active uniform) and
    /// for a name with a NUL.
    pub fn uniform_location(
        &self,
        program: &Program,
        name: &str,
    ) -> Result<Option<UniformLocation>, Error> {
        let program = program.name_in(self.id)?;
        let Ok(name) = CString::new(name) else {
            return Ok(None);
        };
        let gl = self.gl()?;
        // SAFETY: a NUL-terminated name that lives during the call.
        let location = unsafe { (gl.get_uniform_location)(program, name.as_ptr()) };
        Ok((location >= 0).then(|| UniformLocation::new(location, self.id)))
    }

    /// `glUniform{n}fv` with `values.len() / n` elements; `n` 1 to 4 and
    /// `values` a non-empty multiple of `n`.
    pub fn uniform_float(
        &self,
        location: &UniformLocation,
        n: usize,
        values: &[f32],
    ) -> Result<(), Error> {
        let location = location.location_in(self.id)?;
        let count = elements(n, values.len())?;
        let gl = self.gl()?;
        let function = match n {
            1 => gl.uniform1fv,
            2 => gl.uniform2fv,
            3 => gl.uniform3fv,
            _ => gl.uniform4fv,
        };
        // SAFETY: the driver reads at most `count * n` floats, the slice's
        // length.
        unsafe { function(location, count, values.as_ptr()) };
        Ok(())
    }

    /// `glUniform{n}iv`, as [`GlContext::uniform_float`].
    pub fn uniform_int(
        &self,
        location: &UniformLocation,
        n: usize,
        values: &[i32],
    ) -> Result<(), Error> {
        let location = location.location_in(self.id)?;
        let count = elements(n, values.len())?;
        let gl = self.gl()?;
        let function = match n {
            1 => gl.uniform1iv,
            2 => gl.uniform2iv,
            3 => gl.uniform3iv,
            _ => gl.uniform4iv,
        };
        // SAFETY: as in `uniform_float`.
        unsafe { function(location, count, values.as_ptr()) };
        Ok(())
    }
}

impl GlContext {
    /// `glUniform{n}uiv`, as [`GlContext::uniform_float`].
    pub fn uniform_uint(
        &self,
        location: &UniformLocation,
        n: usize,
        values: &[u32],
    ) -> Result<(), Error> {
        let location = location.location_in(self.id)?;
        let count = elements(n, values.len())?;
        let gl = self.gl()?;
        let function = match n {
            1 => gl.uniform1uiv,
            2 => gl.uniform2uiv,
            3 => gl.uniform3uiv,
            _ => gl.uniform4uiv,
        };
        // SAFETY: as in `uniform_float`.
        unsafe { function(location, count, values.as_ptr()) };
        Ok(())
    }

    /// `glUniformMatrix{columns}x{rows}fv` without transposition, with
    /// `values.len() / (columns * rows)` matrices; `columns` and `rows` 2 to
    /// 4 and `values` a non-empty multiple of their product.
    pub fn uniform_matrix(
        &self,
        location: &UniformLocation,
        columns: usize,
        rows: usize,
        values: &[f32],
    ) -> Result<(), Error> {
        let location = location.location_in(self.id)?;
        if !(2..=4).contains(&columns) || !(2..=4).contains(&rows) {
            return Err(Error::Refused("uniform matrix shape"));
        }
        let size = columns * rows;
        if values.is_empty() || !values.len().is_multiple_of(size) {
            return Err(Error::Refused("uniform values"));
        }
        let count =
            i32::try_from(values.len() / size).map_err(|_| Error::Refused("uniform values"))?;
        let gl = self.gl()?;
        let function = match (columns, rows) {
            (2, 2) => gl.uniform_matrix2fv,
            (3, 3) => gl.uniform_matrix3fv,
            (4, 4) => gl.uniform_matrix4fv,
            (2, 3) => gl.uniform_matrix2x3fv,
            (3, 2) => gl.uniform_matrix3x2fv,
            (2, 4) => gl.uniform_matrix2x4fv,
            (4, 2) => gl.uniform_matrix4x2fv,
            (3, 4) => gl.uniform_matrix3x4fv,
            _ => gl.uniform_matrix4x3fv,
        };
        // SAFETY: the driver reads `count * columns * rows` floats, the
        // slice's length.
        unsafe { function(location, count, 0, values.as_ptr()) };
        Ok(())
    }
}

/// The element count of a `glUniform*v` call: `len / n`, with `n` 1 to 4
/// and `len` a non-empty multiple of `n`.
fn elements(n: usize, len: usize) -> Result<i32, Error> {
    if !(1..=4).contains(&n) || len == 0 || !len.is_multiple_of(n) {
        return Err(Error::Refused("uniform values"));
    }
    i32::try_from(len / n).map_err(|_| Error::Refused("uniform values"))
}

#[cfg(test)]
mod tests {
    use super::elements;

    #[test]
    fn uniform_counts() {
        assert_eq!(elements(3, 9).ok(), Some(3));
        assert_eq!(elements(1, 1).ok(), Some(1));
        assert!(elements(3, 8).is_err());
        assert!(elements(0, 0).is_err());
        assert!(elements(5, 5).is_err());
        assert!(elements(2, 0).is_err());
    }
}
