use super::image::Image;
use super::{Cell, VmResult};

const MAX_STEPS: usize = 50_000;
const MAX_STRING: usize = 1024;
const RETURN_TO_HOST: Cell = -1;

const LOAD_PRI: Cell = 1;
const LOAD_ALT: Cell = 2;
const LOAD_S_PRI: Cell = 3;
const LOAD_S_ALT: Cell = 4;
const LOAD_I: Cell = 9;
const CONST_PRI: Cell = 11;
const CONST_ALT: Cell = 12;
const ADDR_PRI: Cell = 13;
const ADDR_ALT: Cell = 14;
const STOR_PRI: Cell = 15;
const STOR_ALT: Cell = 16;
const STOR_S_PRI: Cell = 17;
const STOR_S_ALT: Cell = 18;
const STOR_I: Cell = 23;
const LIDX: Cell = 25;
const IDXADDR: Cell = 27;
const MOVE_PRI: Cell = 33;
const MOVE_ALT: Cell = 34;
const XCHG: Cell = 35;
const PUSH_PRI: Cell = 36;
const PUSH_ALT: Cell = 37;
const PUSH_C: Cell = 39;
const PUSH: Cell = 40;
const PUSH_S: Cell = 41;
const POP_PRI: Cell = 42;
const POP_ALT: Cell = 43;
const STACK: Cell = 44;
const HEAP: Cell = 45;
const PROC: Cell = 46;
const RET: Cell = 47;
const RETN: Cell = 48;
const CALL: Cell = 49;
const CALL_PRI: Cell = 50;
const JUMP: Cell = 51;
const JREL: Cell = 52;
const JZER: Cell = 53;
const JNZ: Cell = 54;
const JEQ: Cell = 55;
const JNEQ: Cell = 56;
const JLESS: Cell = 57;
const JLEQ: Cell = 58;
const JGRTR: Cell = 59;
const JGEQ: Cell = 60;
const JSLESS: Cell = 61;
const JSLEQ: Cell = 62;
const JSGRTR: Cell = 63;
const JSGEQ: Cell = 64;
const SHL: Cell = 65;
const SHR: Cell = 66;
const SSHR: Cell = 67;
const SMUL: Cell = 72;
const ADD: Cell = 78;
const SUB: Cell = 79;
const SUB_ALT: Cell = 80;
const AND: Cell = 81;
const OR: Cell = 82;
const XOR: Cell = 83;
const NOT: Cell = 84;
const NEG: Cell = 85;
const INVERT: Cell = 86;
const ADD_C: Cell = 87;
const SMUL_C: Cell = 88;
const ZERO_PRI: Cell = 89;
const ZERO_ALT: Cell = 90;
const ZERO: Cell = 91;
const ZERO_S: Cell = 92;
const EQ: Cell = 95;
const NEQ: Cell = 96;
const LESS: Cell = 97;
const LEQ: Cell = 98;
const GRTR: Cell = 99;
const GEQ: Cell = 100;
const SLESS: Cell = 101;
const SLEQ: Cell = 102;
const SGRTR: Cell = 103;
const SGEQ: Cell = 104;
const EQ_C_PRI: Cell = 105;
const EQ_C_ALT: Cell = 106;
const INC_PRI: Cell = 107;
const INC_ALT: Cell = 108;
const INC: Cell = 109;
const INC_S: Cell = 110;
const INC_I: Cell = 111;
const DEC_PRI: Cell = 112;
const DEC_ALT: Cell = 113;
const DEC: Cell = 114;
const DEC_S: Cell = 115;
const DEC_I: Cell = 116;
const MOVS: Cell = 117;
const FILL: Cell = 119;
const HALT: Cell = 120;
const BOUNDS: Cell = 121;
const SYSREQ_PRI: Cell = 122;
const SYSREQ_C: Cell = 123;
const JUMP_PRI: Cell = 128;
const SWITCH: Cell = 129;
const CASETBL: Cell = 130;
const PUSHADDR: Cell = 133;
const NOP: Cell = 134;
const BREAK: Cell = 137;

pub(super) struct Vm {
    pub image: Image,
    memory: Vec<Cell>,
    stack: Cell,
    heap: Cell,
    data_end: Cell,
    frame: Cell,
    pc: usize,
}

impl Vm {
    pub fn new(image: Image) -> Self {
        let mut memory = vec![0; image.stack_top as usize / 4];
        memory[..image.data.len()].copy_from_slice(&image.data);
        let data_end = (image.data.len() * 4) as Cell;
        Self {
            stack: image.stack_top,
            heap: data_end,
            data_end,
            image,
            memory,
            frame: 0,
            pc: 0,
        }
    }

    fn memory_index(&self, address: Cell) -> VmResult<usize> {
        if address >= 0
            && address % 4 == 0
            && (address < self.heap || (self.stack..self.image.stack_top).contains(&address))
        {
            return Ok(address as usize / 4);
        }
        Err(format!("invalid Pawn address {address}"))
    }

    pub fn read(&self, address: Cell) -> VmResult<Cell> {
        Ok(self.memory[self.memory_index(address)?])
    }

    fn write(&mut self, address: Cell, value: Cell) -> VmResult<()> {
        let index = self.memory_index(address)?;
        self.memory[index] = value;
        Ok(())
    }

    pub fn string(&self, address: Cell) -> VmResult<String> {
        let packed = self.read(address)? as u32 > 255;
        let mut bytes = Vec::new();
        let cells = if packed { MAX_STRING / 4 } else { MAX_STRING };
        for index in 0..cells {
            let cell = self.read(address.wrapping_add((index * 4) as Cell))?;
            let word = cell.to_be_bytes();
            let chars = if packed { &word[..] } else { &word[3..] };
            for &byte in chars {
                if byte == 0 {
                    return Ok(String::from_utf8_lossy(&bytes).into_owned());
                }
                bytes.push(byte);
            }
        }
        Err("Pawn string is too long or unterminated".into())
    }

    pub fn write_string(&mut self, address: Cell, length: Cell, value: &str) -> VmResult<Cell> {
        let mut end = value.len().min(length.max(0) as usize);
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        for (index, byte) in value.bytes().take(end).chain([0]).enumerate() {
            self.write(address.wrapping_add((index * 4) as Cell), Cell::from(byte))?;
        }
        Ok(end as Cell)
    }

    fn set_stack(&mut self, stack: Cell) -> VmResult<()> {
        if stack % 4 != 0 || !(self.heap..=self.image.stack_top).contains(&stack) {
            return Err("Pawn stack overflow or underflow".into());
        }
        self.stack = stack;
        Ok(())
    }

    fn push(&mut self, cell: Cell) -> VmResult<()> {
        self.set_stack(self.stack - 4)?;
        self.write(self.stack, cell)
    }

    fn pop(&mut self) -> VmResult<Cell> {
        let value = self.read(self.stack)?;
        self.set_stack(self.stack + 4)?;
        Ok(value)
    }

    fn operand(&mut self) -> VmResult<Cell> {
        let cell = *self
            .image
            .code
            .get(self.pc)
            .ok_or("Pawn instruction outside code")?;
        self.pc += 1;
        Ok(cell)
    }

    fn jump(&mut self, address: Cell) -> VmResult<()> {
        if address < 0 || address % 4 != 0 || address as usize / 4 >= self.image.code.len() {
            return Err("Pawn jump outside code".into());
        }
        self.pc = address as usize / 4;
        Ok(())
    }

    fn stack_args(&self) -> VmResult<Vec<Cell>> {
        let bytes = self.read(self.stack)?;
        if bytes % 4 != 0 || !(0..=128 * 4).contains(&bytes) {
            return Err("invalid Pawn native argument count".into());
        }
        (0..bytes)
            .step_by(4)
            .map(|offset| self.read(self.stack + 4 + offset))
            .collect()
    }

    pub fn call(
        &mut self,
        public: &str,
        args: &[Cell],
        mut native: impl FnMut(&mut Vm, usize, &[Cell]) -> VmResult<Cell>,
    ) -> VmResult<Option<Cell>> {
        let Some(&address) = self.image.publics.get(public) else {
            return Ok(None);
        };
        self.stack = self.image.stack_top;
        self.heap = self.data_end;
        self.frame = 0;
        self.jump(address)?;
        for &arg in args.iter().rev() {
            self.push(arg)?;
        }
        self.push((args.len() * 4) as Cell)?;
        self.push(RETURN_TO_HOST)?;

        let (mut pri, mut alt) = (0 as Cell, 0 as Cell);
        for _ in 0..MAX_STEPS {
            let opcode = self.operand()?;
            match opcode {
                LOAD_PRI | LOAD_ALT | LOAD_S_PRI | LOAD_S_ALT => {
                    let mut address = self.operand()?;
                    if matches!(opcode, LOAD_S_PRI | LOAD_S_ALT) {
                        address = self.frame.wrapping_add(address);
                    }
                    let value = self.read(address)?;
                    if matches!(opcode, LOAD_PRI | LOAD_S_PRI) {
                        pri = value;
                    } else {
                        alt = value;
                    }
                }
                LOAD_I => pri = self.read(pri)?,
                CONST_PRI => pri = self.operand()?,
                CONST_ALT => alt = self.operand()?,
                ADDR_PRI => pri = self.frame.wrapping_add(self.operand()?),
                ADDR_ALT => alt = self.frame.wrapping_add(self.operand()?),
                STOR_PRI | STOR_ALT | STOR_S_PRI | STOR_S_ALT | ZERO | ZERO_S => {
                    let mut address = self.operand()?;
                    if matches!(opcode, STOR_S_PRI | STOR_S_ALT | ZERO_S) {
                        address = self.frame.wrapping_add(address);
                    }
                    let value = match opcode {
                        STOR_PRI | STOR_S_PRI => pri,
                        STOR_ALT | STOR_S_ALT => alt,
                        _ => 0,
                    };
                    self.write(address, value)?;
                }
                STOR_I => self.write(alt, pri)?,
                LIDX => pri = self.read(alt.wrapping_add(pri.wrapping_mul(4)))?,
                IDXADDR => pri = alt.wrapping_add(pri.wrapping_mul(4)),
                MOVE_PRI => pri = alt,
                MOVE_ALT => alt = pri,
                XCHG => std::mem::swap(&mut pri, &mut alt),
                PUSH_PRI => self.push(pri)?,
                PUSH_ALT => self.push(alt)?,
                PUSH_C | PUSH | PUSH_S | PUSHADDR => {
                    let value = self.operand()?;
                    let value = match opcode {
                        PUSH => self.read(value)?,
                        PUSH_S => self.read(self.frame.wrapping_add(value))?,
                        PUSHADDR => self.frame.wrapping_add(value),
                        _ => value,
                    };
                    self.push(value)?;
                }
                POP_PRI => pri = self.pop()?,
                POP_ALT => alt = self.pop()?,
                STACK => {
                    let delta = self.operand()?;
                    alt = self.stack;
                    self.set_stack(self.stack.checked_add(delta).ok_or("Pawn stack overflow")?)?;
                }
                HEAP => {
                    let delta = self.operand()?;
                    alt = self.heap;
                    let heap = self.heap.checked_add(delta).ok_or("Pawn heap overflow")?;
                    if heap % 4 != 0 || !(self.data_end..=self.stack).contains(&heap) {
                        return Err("Pawn heap overflow or underflow".into());
                    }
                    self.heap = heap;
                }
                PROC => {
                    self.push(self.frame)?;
                    self.frame = self.stack;
                }
                RET | RETN => {
                    self.set_stack(self.frame)?;
                    self.frame = self.pop()?;
                    let target = self.pop()?;
                    if target == RETURN_TO_HOST {
                        return Ok(Some(pri));
                    }
                    if opcode == RETN {
                        let bytes = self.pop()?;
                        if bytes < 0 {
                            return Err("negative Pawn argument size".into());
                        }
                        self.set_stack(self.stack.checked_add(bytes).ok_or("invalid Pawn frame")?)?;
                    }
                    self.jump(target)?;
                }
                CALL | CALL_PRI => {
                    let target = if opcode == CALL { self.operand()? } else { pri };
                    self.push((self.pc * 4) as Cell)?;
                    self.jump(target)?;
                }
                JUMP | JREL | JUMP_PRI => {
                    let target = if opcode == JUMP_PRI {
                        pri
                    } else {
                        self.operand()?
                    };
                    let target = if opcode == JREL {
                        ((self.pc * 4) as Cell).wrapping_add(target)
                    } else {
                        target
                    };
                    self.jump(target)?;
                }
                JZER..=JSGEQ => {
                    let target = self.operand()?;
                    let take = match opcode {
                        JZER => pri == 0,
                        JNZ => pri != 0,
                        JEQ => pri == alt,
                        JNEQ => pri != alt,
                        JLESS => (pri as u32) < alt as u32,
                        JLEQ => (pri as u32) <= alt as u32,
                        JGRTR => (pri as u32) > alt as u32,
                        JGEQ => (pri as u32) >= alt as u32,
                        JSLESS => pri < alt,
                        JSLEQ => pri <= alt,
                        JSGRTR => pri > alt,
                        JSGEQ => pri >= alt,
                        _ => unreachable!(),
                    };
                    if take {
                        self.jump(target)?;
                    }
                }
                SHL => pri = pri.wrapping_shl(alt as u32),
                SHR => pri = (pri as u32).wrapping_shr(alt as u32) as Cell,
                SSHR => pri = pri.wrapping_shr(alt as u32),
                SMUL => pri = pri.wrapping_mul(alt),
                ADD => pri = pri.wrapping_add(alt),
                SUB => pri = pri.wrapping_sub(alt),
                SUB_ALT => pri = alt.wrapping_sub(pri),
                AND => pri &= alt,
                OR => pri |= alt,
                XOR => pri ^= alt,
                NOT => pri = Cell::from(pri == 0),
                NEG => pri = pri.wrapping_neg(),
                INVERT => pri = !pri,
                ADD_C => pri = pri.wrapping_add(self.operand()?),
                SMUL_C => pri = pri.wrapping_mul(self.operand()?),
                ZERO_PRI => pri = 0,
                ZERO_ALT => alt = 0,
                EQ => pri = Cell::from(pri == alt),
                NEQ => pri = Cell::from(pri != alt),
                LESS => pri = Cell::from((pri as u32) < alt as u32),
                LEQ => pri = Cell::from((pri as u32) <= alt as u32),
                GRTR => pri = Cell::from((pri as u32) > alt as u32),
                GEQ => pri = Cell::from((pri as u32) >= alt as u32),
                SLESS => pri = Cell::from(pri < alt),
                SLEQ => pri = Cell::from(pri <= alt),
                SGRTR => pri = Cell::from(pri > alt),
                SGEQ => pri = Cell::from(pri >= alt),
                EQ_C_PRI => pri = Cell::from(pri == self.operand()?),
                EQ_C_ALT => pri = Cell::from(alt == self.operand()?),
                INC_PRI => pri = pri.wrapping_add(1),
                INC_ALT => alt = alt.wrapping_add(1),
                DEC_PRI => pri = pri.wrapping_sub(1),
                DEC_ALT => alt = alt.wrapping_sub(1),
                INC | INC_S | INC_I | DEC | DEC_S | DEC_I => {
                    let address = match opcode {
                        INC_I | DEC_I => pri,
                        INC_S | DEC_S => self.frame.wrapping_add(self.operand()?),
                        _ => self.operand()?,
                    };
                    let delta = if matches!(opcode, INC | INC_S | INC_I) {
                        1
                    } else {
                        -1
                    };
                    self.write(address, self.read(address)?.wrapping_add(delta))?;
                }
                MOVS | FILL => {
                    let bytes = self.operand()?;
                    if bytes % 4 != 0 || !(0..=4096).contains(&bytes) {
                        return Err("unsupported Pawn memory copy size".into());
                    }
                    for offset in (0..bytes).step_by(4) {
                        let value = if opcode == MOVS {
                            self.read(pri.wrapping_add(offset))?
                        } else {
                            pri
                        };
                        self.write(alt.wrapping_add(offset), value)?;
                    }
                }
                HALT => {
                    let status = self.operand()?;
                    if status != 0 {
                        return Err(format!("Pawn halt status {status}"));
                    }
                    return Ok(Some(pri));
                }
                BOUNDS => {
                    if pri as u32 > self.operand()? as u32 {
                        return Err("Pawn array index out of bounds".into());
                    }
                }
                SYSREQ_PRI | SYSREQ_C => {
                    let index = if opcode == SYSREQ_PRI {
                        pri
                    } else {
                        self.operand()?
                    };
                    let args = self.stack_args()?;
                    pri = native(self, index as usize, &args)?;
                }
                SWITCH => {
                    let table = self.operand()?;
                    self.jump(table)?;
                    if self.operand()? != CASETBL {
                        return Err("invalid Pawn switch table".into());
                    }
                    let count = self.operand()?;
                    if !(0..=1024).contains(&count) {
                        return Err("invalid Pawn switch size".into());
                    }
                    let mut target = self.operand()?;
                    for _ in 0..count {
                        let value = self.operand()?;
                        let address = self.operand()?;
                        if value == pri {
                            target = address;
                            break;
                        }
                    }
                    self.jump(target)?;
                }
                NOP | BREAK => {}
                _ => return Err(format!("unsupported Pawn opcode {opcode}")),
            }
        }
        Err("Pawn instruction limit exceeded".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_an_unbounded_pawn_callback() {
        let mut vm = Vm::new(Image {
            code: vec![JUMP, 0],
            data: Vec::new(),
            stack_top: 64,
            publics: [("loop".into(), 0)].into(),
            natives: Vec::new(),
        });
        let error = vm.call("loop", &[], |_, _, _| unreachable!()).unwrap_err();
        assert_eq!(error, "Pawn instruction limit exceeded");
    }
}
