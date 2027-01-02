import { useId, useRef, useState, type FormEvent } from 'react'
import { Input, Popover, Button, Radio, RadioGroup } from '@heroui/react'
import { ChevronDown, GitBranch, LoaderCircle } from 'lucide-react'
import { DEFAULT_PLUGIN_REPOSITORY } from '../../../api/tauri'
import { DEFAULT_GITHUB_MIRROR_SITE } from './pluginRepositorySource'
import { useT } from '../../i18n'

type SourceOption = 'official' | 'mirror' | 'custom'
const sourceOption = (repository: string, mirror: string | null): SourceOption => repository === DEFAULT_PLUGIN_REPOSITORY
  ? mirror !== null ? 'mirror' : 'official' : 'custom'
const failureText = (failure: unknown) => String(failure).replace(/^Error: /, '')

export function PluginSourceSettings({ source, mirror, mirrorSite, saving, disabled, onChange }: {
  source: string
  mirror: string | null
  mirrorSite: string
  saving: boolean
  disabled: boolean
  onChange: (repository: string, mirror: string | null) => Promise<void>
}) {
  const t = useT()
  const id = useId()
  const currentOption = sourceOption(source, mirror)
  const [open, setOpen] = useState(false)
  const [draft, setDraft] = useState(source)
  const [draftMirror, setDraftMirror] = useState(mirror ?? mirrorSite)
  const [selection, setSelection] = useState<SourceOption>(currentOption)
  const [error, setError] = useState('')
  const input = useRef<HTMLInputElement | null>(null)
  const labels = { official: 'pluginMarket.sourceOfficial', mirror: 'pluginMarket.mirror', custom: 'pluginMarket.sourceCustom' } as const

  const apply = async (repository: string, nextMirror: string | null) => {
    if (saving || disabled || !repository) return
    setError('')
    try {
      await onChange(repository, nextMirror)
      setOpen(false)
    } catch (failure) {
      setError(failureText(failure))
    }
  }
  const choose = (option: SourceOption) => {
    setSelection(option)
    setError('')
    if (option === 'custom') {
      requestAnimationFrame(() => input.current?.focus())
      return
    }
    if (option === currentOption) return
    if (option === 'mirror') void apply(DEFAULT_PLUGIN_REPOSITORY, draftMirror)
    else void apply(DEFAULT_PLUGIN_REPOSITORY, null)
  }
  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (selection === 'custom') {
      const repository = draft.trim()
      if (!repository) return
      if (repository !== source) void apply(repository, null)
      return
    }
    if (selection === 'mirror') {
      if (!draftMirror.trim()) return
      void apply(DEFAULT_PLUGIN_REPOSITORY, draftMirror)
    }
  }

  return (
    <Popover isOpen={open} onOpenChange={(value) => {
      if (value) {
        setDraft(currentOption === 'custom' ? source : '')
        setDraftMirror(mirror ?? mirrorSite)
        setSelection(currentOption)
        setError('')
      }
      setOpen(value)
    }}>
      <Popover.Trigger>
        <Button variant="outline" size="sm" className="ct-market-toolbar-btn" isDisabled={disabled}>
          {saving ? <LoaderCircle size={15} className="ct-market-spin" aria-hidden="true" /> : <GitBranch size={15} aria-hidden="true" />}
          <span>{t('pluginMarket.source')} · {t(labels[currentOption])}</span>
          <ChevronDown size={12} aria-hidden="true" />
        </Button>
      </Popover.Trigger>
      <Popover.Content className="ct-market-source-popover" placement="bottom end">
        <Popover.Dialog aria-labelledby={`${id}-title`}>
          <form onSubmit={submit} className="ct-market-source-form" aria-busy={saving}>
            <Popover.Heading id={`${id}-title`}>{t('pluginMarket.source')}</Popover.Heading>
            <p>{t('pluginMarket.sourceCurrent', { repository: source })}</p>
            {saving && <p className="ct-market-source-busy" role="status">
              <LoaderCircle size={13} className="ct-market-spin" aria-hidden="true" />{t('pluginMarket.sourceChecking')}
            </p>}
            <RadioGroup
              name={`${id}-source`}
              value={selection}
              onChange={(value) => choose(value as SourceOption)}
              isDisabled={saving || disabled}
              aria-labelledby={`${id}-title`}
            >
              {(['official', 'mirror', 'custom'] as const).map((option) => (
                <div className="ct-market-source-block" key={option}>
                  <Radio value={option}>
                    <Radio.Content>
                      <Radio.Control><Radio.Indicator /></Radio.Control>
                      <span>{t(labels[option])}</span>
                      {option !== 'custom' && <small>{option === 'official' ? 'GitHub' : mirror ?? mirrorSite}</small>}
                    </Radio.Content>
                  </Radio>
                  {option === 'mirror' && selection === 'mirror' && <p className="ct-market-source-note">{t('pluginMarket.mirrorHint')}</p>}
                  {option === 'mirror' && selection === 'mirror' && <div className="ct-market-source-custom">
                    <Input id={`${id}-mirror`} variant="secondary" fullWidth disabled={saving || disabled} value={draftMirror}
                      onChange={(event) => { setDraftMirror(event.target.value); setError('') }}
                      placeholder={DEFAULT_GITHUB_MIRROR_SITE} maxLength={256}
                      spellCheck={false} autoCapitalize="none" autoCorrect="off" aria-label={t('pluginMarket.mirrorSiteAddress')}
                      aria-invalid={!!error} aria-describedby={`${id}-mirror-help${error ? ` ${id}-error` : ''}`} />
                    <p id={`${id}-mirror-help`}>{t('pluginMarket.mirrorSiteHelp')}</p>
                  </div>}
                  {option === 'custom' && selection === 'custom' && <div className="ct-market-source-custom">
                    <Input ref={input} id={`${id}-input`} variant="secondary" fullWidth disabled={saving || disabled} value={draft}
                      onChange={(event) => { setDraft(event.target.value); setError('') }}
                      placeholder="https://github.com/owner/repository" maxLength={256} required
                      spellCheck={false} autoCapitalize="none" autoCorrect="off" aria-label={t('pluginMarket.sourceAddress')}
                      aria-invalid={!!error} aria-describedby={`${id}-help${error ? ` ${id}-error` : ''}`} />
                    <p id={`${id}-help`}>{t('pluginMarket.sourceStructure')}</p>
                  </div>}
                </div>
              ))}
            </RadioGroup>
            {error && <p id={`${id}-error`} className="ct-market-source-error" role="alert">{error}</p>}
          </form>
        </Popover.Dialog>
      </Popover.Content>
    </Popover>
  )
}
