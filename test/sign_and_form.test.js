const test = require('node:test')
const assert = require('node:assert/strict')
const { createSerializer, createDeserializer } = require('bedrock-protocol/src/transforms/serializer')
const { Bot } = require('../lib/botManager')

function makeMockBot () {
  const bot = new Bot('test_sign_bot', {
    host: 'Donutsmp.net',
    port: 19132,
    version: '1.26.60',
    username: 'SignTestBot',
    offline: true
  })
  const sent = []
  bot.status = 'spawned'
  bot.client = {
    write: (name, params) => sent.push({ name, params }),
    queue: (name, params) => sent.push({ name, params })
  }
  return { bot, sent }
}

test('SignGUI: block_entity_data + open_sign -> submitSign encodes valid bedrock_1.26.60 packet', () => {
  const { bot, sent } = makeMockBot()
  const ser = createSerializer('1.26.60')
  const des = createDeserializer('1.26.60')

  const serverSignNbt = {
    type: 'compound',
    name: '',
    value: {
      id: { type: 'string', value: 'Sign' },
      x: { type: 'int', value: 12 },
      y: { type: 'int', value: 65 },
      z: { type: 'int', value: -34 },
      IsWaxed: { type: 'byte', value: 0 },
      LockedForEditingBy: { type: 'long', value: 999n },
      FrontText: {
        type: 'compound',
        value: {
          HideGlowOutline: { type: 'byte', value: 0 },
          IgnoreLighting: { type: 'byte', value: 0 },
          PersistFormatting: { type: 'byte', value: 1 },
          SignTextColor: { type: 'int', value: -16777216 },
          Text: { type: 'string', value: '\n^^^^^^^^^^^^^^^\nEnter item name\n' },
          TextOwner: { type: 'string', value: '' }
        }
      },
      BackText: {
        type: 'compound',
        value: {
          HideGlowOutline: { type: 'byte', value: 0 },
          IgnoreLighting: { type: 'byte', value: 0 },
          PersistFormatting: { type: 'byte', value: 1 },
          SignTextColor: { type: 'int', value: -16777216 },
          Text: { type: 'string', value: '' },
          TextOwner: { type: 'string', value: '' }
        }
      }
    }
  }

  bot._handleSignBlockEntityData({ position: { x: 12, y: 65, z: -34 }, nbt: serverSignNbt })
  bot._handleOpenSign({ position: { x: 12, y: 65, z: -34 }, is_front: true })

  assert.equal(bot.signEditor.open, true)
  assert.deepEqual(bot.signEditor.lines, ['', '^^^^^^^^^^^^^^^', 'Enter item name', ''])

  // Single-string submit should replace line 1 and preserve lines 2-4
  const res = bot.submitSign('diamond')
  assert.equal(res.ok, true)
  assert.deepEqual(res.lines, ['diamond', '^^^^^^^^^^^^^^^', 'Enter item name', ''])
  assert.equal(bot.signEditor.open, false)
  assert.equal(sent.length, 1)
  assert.equal(sent[0].name, 'block_entity_data')

  const rawBuf = ser.createPacketBuffer(sent[0])
  const decoded = des.parsePacketBuffer(rawBuf)
  assert.equal(decoded.data.name, 'block_entity_data')
  assert.deepEqual(decoded.data.params.position, { x: 12, y: 65, z: -34 })
  assert.equal(decoded.data.params.nbt.value.LockedForEditingBy.value, -1n)
  assert.equal(
    decoded.data.params.nbt.value.FrontText.value.Text.value,
    'diamond\n^^^^^^^^^^^^^^^\nEnter item name\n'
  )
})

test('SignGUI: open_sign before block_entity_data still hydrates lines and supports array submit & cancel', () => {
  const { bot, sent } = makeMockBot()
  bot._handleOpenSign({ position: { x: 1, y: 2, z: 3 }, is_front: false })
  assert.equal(bot.signEditor.open, true)
  assert.deepEqual(bot.signEditor.lines, ['', '', '', ''])

  bot._handleSignBlockEntityData({
    position: { x: 1, y: 2, z: 3 },
    nbt: {
      type: 'compound',
      name: '',
      value: {
        id: { type: 'string', value: 'HangingSign' },
        BackText: { type: 'compound', value: { Text: { type: 'string', value: '\nEnter amount\n\n' } } }
      }
    }
  })
  assert.deepEqual(bot.signEditor.lines, ['', 'Enter amount', '', ''])

  bot.submitSign(['64', 'Enter amount', '', ''])
  assert.equal(sent.length, 1)
  assert.equal(sent[0].params.nbt.value.id.value, 'HangingSign')
  assert.equal(sent[0].params.nbt.value.BackText.value.Text.value, '64\nEnter amount\n\n')

  // Cancel sends unchanged lines and closes editor
  bot._handleOpenSign({ position: { x: 1, y: 2, z: 3 }, is_front: false })
  bot.cancelSign()
  assert.equal(bot.signEditor.open, false)
  assert.equal(sent.length, 2)
})

test('SignGUI: DonutSMP down-arrow prompt auto-detects Line 4 (inputLine = 3)', () => {
  const { bot, sent } = makeMockBot()
  bot._handleSignBlockEntityData({
    position: { x: -10, y: -47, z: 20 },
    nbt: {
      type: 'compound',
      name: '',
      value: {
        id: { type: 'string', value: 'Sign' },
        BackText: { type: 'compound', value: { Text: { type: 'string', value: '\nSearch Orders\n↓↓↓↓↓↓↓↓↓↓↓↓\n ' } } }
      }
    }
  })
  bot._handleOpenSign({ position: { x: -10, y: -47, z: 20 }, is_front: false })
  assert.equal(bot.signEditor.inputLine, 3)

  const res = bot.submitSign('diamond')
  assert.deepEqual(res.lines, ['', 'Search Orders', '↓↓↓↓↓↓↓↓↓↓↓↓', 'diamond'])
  assert.equal(sent[0].params.nbt.value.BackText.value.Text.value, '\nSearch Orders\n↓↓↓↓↓↓↓↓↓↓↓↓\ndiamond')
})

test('ModalForm: custom_form submit and cancel serialize cleanly in bedrock_1.26.60', () => {
  const { bot, sent } = makeMockBot()
  const ser = createSerializer('1.26.60')
  const des = createDeserializer('1.26.60')

  bot._handleModalFormRequest({
    form_id: 77,
    data: JSON.stringify({
      type: 'custom_form',
      title: '§aSearch Item',
      content: [
        { type: 'input', text: 'Item Name', placeholder: 'diamond', default: '' }
      ]
    })
  })
  assert.equal(bot.modalForm.open, true)
  assert.equal(bot.modalForm.title, 'Search Item')
  assert.equal(bot.modalForm.elements.length, 1)

  bot.submitModalForm(['buckets'])
  assert.equal(bot.modalForm.open, false)
  assert.equal(sent.length, 1)

  const buf1 = ser.createPacketBuffer(sent[0])
  const dec1 = des.parsePacketBuffer(buf1)
  assert.equal(dec1.data.params.form_id, 77)
  assert.equal(dec1.data.params.has_response_data, true)
  assert.equal(dec1.data.params.data, '["buckets"]')

  bot._handleModalFormRequest({
    form_id: 78,
    data: JSON.stringify({ type: 'modal', title: 'Confirm', content: 'Are you sure?', button1: 'Yes', button2: 'No' })
  })
  bot.cancelModalForm()
  assert.equal(bot.modalForm.open, false)
  const buf2 = ser.createPacketBuffer(sent[1])
  const dec2 = des.parsePacketBuffer(buf2)
  assert.equal(dec2.data.params.form_id, 78)
  assert.equal(dec2.data.params.has_cancel_reason, true)
  assert.equal(dec2.data.params.cancel_reason, 'closed')
})
