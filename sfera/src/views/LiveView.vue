<script setup>
// Экран эфиров: только обёртка раздела. Правила — в Rust и контроллере.
import VideoLiveSection from '../components/VideoLiveSection.vue';

defineProps({ state: Object, api: Object });
</script>

<template>
  <VideoLiveSection :state="state" :api="api" />
</template>
