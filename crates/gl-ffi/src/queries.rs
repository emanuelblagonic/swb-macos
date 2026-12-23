//! Query objects (M23 step 5b3, ADR 0060 section 3): the occlusion queries
//! and `TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN`. The GPU process reads a
//! result only after the fence of the flush that ended the query signaled,
//! first `QUERY_RESULT_AVAILABLE`, so no read waits for the GPU.

use crate::Error;
use crate::consts::{
    GL_ANY_SAMPLES_PASSED, GL_ANY_SAMPLES_PASSED_CONSERVATIVE, GL_QUERY_RESULT,
    GL_QUERY_RESULT_AVAILABLE, GL_TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN,
};
use crate::context::GlContext;
use crate::handles::Query;
use crate::images::{delete, generate};

/// The query targets of OpenGL ES 3.0.6 §2.14 and §4.1.6.
const TARGETS: [u32; 3] = [
    GL_ANY_SAMPLES_PASSED,
    GL_ANY_SAMPLES_PASSED_CONSERVATIVE,
    GL_TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN,
];

/// Refuses a target outside [`TARGETS`].
fn check_target(target: u32) -> Result<(), Error> {
    if TARGETS.contains(&target) {
        Ok(())
    } else {
        Err(Error::Refused("query target"))
    }
}

impl GlContext {
    /// `glGenQueries` of one name.
    pub fn create_query(&self) -> Result<Query, Error> {
        let gl = self.gl()?;
        Ok(Query::new(generate(gl.gen_queries)?, self.id))
    }

    /// `glDeleteQueries` of one query.
    pub fn delete_query(&self, query: Query) -> Result<(), Error> {
        let name = query.into_name_in(self.id)?;
        delete(self.gl()?.delete_queries, name);
        Ok(())
    }

    /// `glBeginQuery`.
    pub fn begin_query(&self, target: u32, query: &Query) -> Result<(), Error> {
        check_target(target)?;
        let name = query.name_in(self.id)?;
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.begin_query)(target, name) };
        Ok(())
    }

    /// `glEndQuery`.
    pub fn end_query(&self, target: u32) -> Result<(), Error> {
        check_target(target)?;
        let gl = self.gl()?;
        // SAFETY: one enum.
        unsafe { (gl.end_query)(target) };
        Ok(())
    }

    /// `glGetQueryObjectuiv(QUERY_RESULT_AVAILABLE)`: does not wait.
    pub fn query_result_available(&self, query: &Query) -> Result<bool, Error> {
        Ok(self.query_object(query, GL_QUERY_RESULT_AVAILABLE)? != 0)
    }

    /// `glGetQueryObjectuiv(QUERY_RESULT)`: waits until the result is
    /// there, so the caller asks [`GlContext::query_result_available`]
    /// first.
    pub fn query_result(&self, query: &Query) -> Result<u32, Error> {
        self.query_object(query, GL_QUERY_RESULT)
    }

    fn query_object(&self, query: &Query, pname: u32) -> Result<u32, Error> {
        let name = query.name_in(self.id)?;
        let gl = self.gl()?;
        let mut value = [0u32; 1];
        // SAFETY: both names write one value (OpenGL ES 3.0.6 §6.1.7);
        // room for one.
        unsafe { (gl.get_query_objectuiv)(name, pname, value.as_mut_ptr()) };
        Ok(value[0])
    }
}
