import { FormRow, ToggleRow } from "../../core/designsystem/form.tsx";
import { Card, Select, Tabs, TextField } from "../../core/designsystem/kit.tsx";
import { t, tParts } from "../../../shared/i18n.ts";

export interface MeetingFormValue {
  summaryModel: string;
  boostInputVolume: boolean;
  transcriptionLanguage: string;
  transcriptionGlossary: string;
  scheduledPromptEnabled: boolean;
  scheduledPromptLeadMinutes: number;
  scheduledPromptTrailMinutes: number;
}

type Options = readonly { value: string; label: string }[];

export function MeetingSettingsForm(props: {
  value: MeetingFormValue;
  languageOptions: Options;
  modelOptions: Options;
  summaryModel: string;
  calendar: boolean;
  leadOptions: Options;
  trailOptions: Options;
  onChange: (patch: Partial<MeetingFormValue>) => void;
}) {
  const { value, onChange } = props;
  return (
    <>
      <Card title={t("Recording")}>
        <ToggleRow
          label={t("Boost input volume")}
          hint={t("On a call, you also sound louder to the other side.")}
          help={t("Raises the system microphone input to maximum only while recording, and restores the original level when you stop. On a call, you also sound louder to the other side.")}
          checked={value.boostInputVolume}
          onChange={(boostInputVolume) => onChange({ boostInputVolume })}
        />
      </Card>
      <Card title={t("Transcription")}>
        <FormRow label={t("Language")} help={t("The transcription decoder and the summary prompt use the same language.")}>
          <Tabs id="settings-language" options={props.languageOptions} value={value.transcriptionLanguage} onChange={(transcriptionLanguage) => onChange({ transcriptionLanguage })} />
        </FormRow>
        <FormRow
          label={t("Glossary")}
          hint={t("Separate with commas. Meeting titles and attendees are added automatically.")}
          help={t("List product names and team terms, separated by commas. They are read before transcription starts, so similar-sounding speech is written as these words.")}
        >
          <TextField placeholder={t("Product names, team terms, …")} value={value.transcriptionGlossary} onChange={(transcriptionGlossary) => onChange({ transcriptionGlossary })} />
        </FormRow>
        <div className="form-note">{t("Transcription runs on this device after recording ends. Audio never leaves it.")}</div>
      </Card>
      <Card title={t("Summary")}>
        <FormRow
          label={t("Model")} hint={t("This model summarizes the meeting once transcription finishes.")}
          help={t("The model you choose decides which agent runs the summary. Only models of installed, signed-in agents are shown. Applies from the next summary after you save.")}
        >
          <Select value={props.summaryModel} options={props.modelOptions} onChange={(summaryModel) => onChange({ summaryModel })} />
        </FormRow>
      </Card>
      <Card title={t("Event widget")}>
        {props.calendar ? (
          <>
            <ToggleRow
              label={t("Show the recording widget around event start times")}
              hint={t("Not shown for all-day or private events.")}
              help={t("Finds meetings about to start in the calendar tab's feeds and shows the recording widget. If you record from the widget, the event title becomes the recording title. The call detection widget still appears when this is off.")}
              checked={value.scheduledPromptEnabled}
              onChange={(scheduledPromptEnabled) => onChange({ scheduledPromptEnabled })}
            />
            {value.scheduledPromptEnabled && (
              <FormRow
                label={t("When to show")} hint={t("The widget stays up only during this window.")}
                help={t("Once you start recording from the widget or close it, it won't show again for that meeting.")}
              >
                {tParts("{from} to {until}", {
                  from: (
                    <Select
                      key="from" value={String(value.scheduledPromptLeadMinutes)} options={props.leadOptions}
                      onChange={(lead) => onChange({ scheduledPromptLeadMinutes: Number(lead) })}
                    />
                  ),
                  until: (
                    <Select
                      key="until" value={String(value.scheduledPromptTrailMinutes)} options={props.trailOptions}
                      onChange={(trail) => onChange({ scheduledPromptTrailMinutes: Number(trail) })}
                    />
                  ),
                }).map((part, index) => typeof part !== "string" ? part
                  : part.trim() === "" ? null : <span key={index} className="caption" style={{ flex: "none" }}>{part.trim()}</span>)}
              </FormRow>
            )}
          </>
        ) : (
          <div className="form-note">{t("Turn on the calendar feature to show the recording widget around event start times.")}</div>
        )}
      </Card>
    </>
  );
}
