// Ensamblador ARM64 (NEON) escrito a mano
.text
.p2align 4
.globl _copy_asm            // (dst, src, bytes) bytes multiplo de 128
_copy_asm:
1:  ldp q0,q1,[x1]
    ldp q2,q3,[x1,#32]
    ldp q4,q5,[x1,#64]
    ldp q6,q7,[x1,#96]
    add x1,x1,#128
    stp q0,q1,[x0]
    stp q2,q3,[x0,#32]
    stp q4,q5,[x0,#64]
    stp q6,q7,[x0,#96]
    add x0,x0,#128
    subs x2,x2,#128
    b.ne 1b
    ret
.p2align 4
.globl _luma_asm            // (y, bgra, pixeles) pixeles multiplo de 32
_luma_asm:
    movi v28.16b,#16        // B
    movi v29.16b,#157       // G
    movi v30.16b,#47        // R
    movi v31.16b,#16        // offset
1:  ld4 {v0.16b,v1.16b,v2.16b,v3.16b},[x1],#64
    ld4 {v16.16b,v17.16b,v18.16b,v19.16b},[x1],#64
    umull  v4.8h,v0.8b,v28.8b
    umull2 v5.8h,v0.16b,v28.16b
    umull  v6.8h,v16.8b,v28.8b
    umull2 v7.8h,v16.16b,v28.16b
    umlal  v4.8h,v1.8b,v29.8b
    umlal2 v5.8h,v1.16b,v29.16b
    umlal  v6.8h,v17.8b,v29.8b
    umlal2 v7.8h,v17.16b,v29.16b
    umlal  v4.8h,v2.8b,v30.8b
    umlal2 v5.8h,v2.16b,v30.16b
    umlal  v6.8h,v18.8b,v30.8b
    umlal2 v7.8h,v18.16b,v30.16b
    rshrn  v20.8b,v4.8h,#8
    rshrn2 v20.16b,v5.8h,#8
    rshrn  v21.8b,v6.8h,#8
    rshrn2 v21.16b,v7.8h,#8
    add v20.16b,v20.16b,v31.16b
    add v21.16b,v21.16b,v31.16b
    stp q20,q21,[x0],#32
    subs x2,x2,#32
    b.ne 1b
    ret
